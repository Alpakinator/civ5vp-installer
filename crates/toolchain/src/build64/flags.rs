//! The 64-bit DLL's compiler and linker flags, transcribed from the patch's own recipe.
//!
//! The source is `64bit/tools/x64-dll/build.py --config release --shorten` (the DLL) and
//! `closedlib-stubs/build_stubs.py --config release` (the closed libraries' stubs) at the
//! patch's tag 0.1b5h2, by way of the Linux transcription that built a DLL playing
//! byte-identical games to the release's (ADR-0023). Transcribed, not derived: every list is in
//! the patch's order, because the order is the command line and the command line is part of
//! what a reproducible build reproduces.
//!
//! Three things are not in the patch's recipe, all from ADR-0023; the compiler is the patch's
//! own, LLVM 19.1.7, so nothing is there for the compiler's sake:
//!
//! - the runtime and SDK folders are passed with `/imsvc` ([`sys_include_args`]), because
//!   `vcvars64`, which sets `INCLUDE` on Windows, does not exist elsewhere;
//! - `-fms-compatibility-version=19.43.34808` ([`MSC_VERSION`]), which clang-cl reads from
//!   `cl.exe` on Windows only;
//! - the case aliases' folder last on the include path (`x64::case`), for `<MMSystem.h>` and
//!   the SDK's own mixed-case includes on a case-sensitive file system.
//!
//! And for C++20 and C++23 only, the four switches that keep the old code's meaning
//! ([`standard_switches`]).

use std::path::{Path, PathBuf};

use civ5vp_core::CppStandard;

use crate::pinned::x64::MSVC_COMPATIBILITY_VERSION;

pub const CORE_DLL: &str = "CvGameCore_Expansion2";
pub const DEF_FILE: &str = "CvGameCoreDLL_Expansion2/CvGameCoreDLL.def";
pub const PCH_CPP: &str = "CvGameCoreDLL_Expansion2/_precompile.cpp";
pub const PCH_H: &str = "CvGameCoreDLLPCH.h";
pub const PCH: &str = "CvGameCoreDLLPCH.pch";

/// The file holding the source list (`CPP = [...]`), at the source's root.
pub const SOURCE_LIST: &str = "build_vp_clang.py";

/// The patch's stub sources, inside its source tree.
pub const STUB_DIR: &str = "64bit/tools/x64-dll/closedlib-stubs";
/// `build_stubs.py`'s `--repo`: the patch repository's root, one of the folders a stub source
/// is compiled from.
pub const PATCH_DIR: &str = "64bit";

pub const INCLUDE_DIRS: &[&str] = &[
    "CvWorldBuilderMap/include",
    "CvGameCoreDLLUtil/include",
    "CvLocalization/include",
    "CvGameDatabase/include",
    "FirePlace/include",
    "FirePlace/include/FireWorks",
    "ThirdPartyLibs/Lua51/include",
    "CvGameCoreDLL_Expansion2",
];

pub const SHARED_PREDEFS: &[&str] = &[
    "FXS_IS_DLL",
    "WIN32",
    "_WINDOWS",
    "_USRDLL",
    "EXTERNAL_PAUSING",
    "CVGAMECOREDLL_EXPORTS",
    "FINAL_RELEASE",
    "_CRT_SECURE_NO_WARNINGS",
    "_WINDLL",
    "_HAS_AUTO_PTR_ETC=1",
    "_SILENCE_ALL_CXX17_DEPRECATION_WARNINGS",
    "VP_OUT_OF_PROCESS",
];
pub const RELEASE_PREDEFS: &[&str] = &["STRONG_ASSUMPTIONS", "NDEBUG", "VPRELEASE_ERRORMSG"];

/// Names the list below in the identity of a DLL compiled here, so that one compiled with another
/// list is not used again.
pub const MARKER_LIST: &str = "markers-2";

/// Defines that go on only for a source that has the feature's marker header, in
/// `CvGameCoreDLL_Expansion2/`, for a release that does not list its own (`dll_build` of its
/// `vp64-package.json`, ADR-0050): the `MARKER_DEFINES` of the patch's `tools/x64-dll/build.py` at
/// 0.1b10, in its order. A change here needs the next [`MARKER_LIST`].
pub const MARKER_DEFINES: &[(&str, &[&str])] = &[
    ("VP64HiddenEmbark.h", &["VP64_HIDDEN_EMBARK"]),
    (
        "VP64SpeedDanger.h",
        &["VP64_SPEED_DANGER", "VP64_SPEED_DANGER_DG7"],
    ),
    ("VP64DeferAIDiplomacy.h", &["VP64_DEFER_AI_DIPLOMACY"]),
    ("VP64SpeedSmallHeap.h", &["VP64_SPEED_SMALLHEAP"]),
    ("VP64SpeedPolicy.h", &["VP64_SPEED_POLICY", "VP64_SPEED_PO1"]),
    ("VP64SpeedMissionary.h", &["VP64_SPEED_MISSIONARY"]),
    (
        "VP64SpeedTrade.h",
        &[
            "VP64_SPEED_TRADE",
            "VP64_SPEED_TRADE_TR4",
            "VP64_SPEED_TRADE_TR7",
            "VP64_SPEED_TRADE_TR8",
        ],
    ),
    ("VP64SpeedP4.h", &["VP64_SPEED_P4"]),
    ("VP64SpeedP3.h", &["VP64_SPEED_P3"]),
    ("VP64SpeedP5.h", &["VP64_SPEED_P5"]),
    ("VP64SpeedP6.h", &["VP64_SPEED_P6"]),
    ("VP64SpeedP7.h", &["VP64_SPEED_P7"]),
    ("VP64SpeedP11.h", &["VP64_SPEED_P11"]),
    ("VP64SpeedP14.h", &["VP64_SPEED_P14"]),
    ("VP64SpeedOpenList.h", &["VP64_SPEED_OPENLIST"]),
    ("VP64MtAi.h", &["VP64_MT_AI_C1"]),
    ("VP64MtAiC2.h", &["VP64_MT_AI_C2"]),
    ("VP64MtAiC3.h", &["VP64_MT_AI_C3"]),
    ("VP64MtAiC4.h", &["VP64_MT_AI_C4"]),
    ("VP64MtAiC5.h", &["VP64_MT_AI_C5"]),
    ("VP64MtAiC6.h", &["VP64_MT_AI_C6"]),
    ("VP64MtAiC7a.h", &["VP64_MT_AI_C7A"]),
    ("VP64MtAiC7b.h", &["VP64_MT_AI_C7B"]),
    ("VP64MtAiC8.h", &["VP64_MT_AI_C8"]),
    ("VP64MtAiC10.h", &["VP64_MT_AI_C10"]),
    ("VP64SpeedTargets.h", &["VP64_SPEED_TARGETS"]),
    ("VP64RenderEvents.h", &["VP64_RENDER_EVENTS"]),
];

pub const CL_SUPPRESS: &[&str] = &[
    "invalid-offsetof",
    "tautological-constant-out-of-range-compare",
    "comment",
    "enum-constexpr-conversion",
    "c++11-narrowing",
];

/// `build_all.py --shorten`: the 64-to-32-bit narrowing warnings, reported where they are.
pub const SHORTEN_ARGS: &[&str] = &[
    "-Wshorten-64-to-32",
    "-Xclang",
    "-fno-diagnostics-use-presumed-location",
];

pub const DEFAULT_LIBS: &[&str] = &[
    "winmm.lib",
    "kernel32.lib",
    "user32.lib",
    "gdi32.lib",
    "winspool.lib",
    "comdlg32.lib",
    "advapi32.lib",
    "shell32.lib",
    "ole32.lib",
    "oleaut32.lib",
    "uuid.lib",
    "odbc32.lib",
    "odbccp32.lib",
];

pub const PDB_SOURCE_PATH: &str = "C:\\vpbuild";

/// The release link's repeatability settings: no timestamps, no paths of this machine.
pub fn repro_link() -> Vec<String> {
    vec![
        "/Brepro".to_owned(),
        "/PDBALTPATH:%_PDB%".to_owned(),
        format!("/PDBSOURCEPATH:{PDB_SOURCE_PATH}"),
    ]
}

/// The patch's fix for LTO links that differed run to run (its ticket 0373): LLVM's dead-store
/// elimination decided one store at the edge of its scan limit in a run-dependent order.
pub const LTO_DETERMINISM_LINK: &[&str] = &["/mllvm:-dse-memoryssa-scanlimit=1000"];

/// The closed libraries the patch does not publish, replaced by its stubs, one library each.
pub const STUB_GROUPS: &[&str] = &[
    "CvGameCoreDLLUtil",
    "CvWorldBuilderMap",
    "FLua",
    "FireWorks",
    "lua51",
];

/// The shipped DLLs the game DLL links against, by base name; their import libraries are made
/// from their export tables.
pub const SHIPPED_LIBS: &[&str] = &["CvGameDatabase_x64", "CvLocalization_x64", "lua51_x64"];

pub const STUB_PREDEFS: &[&str] = &[
    "FXS_IS_DLL",
    "WIN32",
    "_WINDOWS",
    "_USRDLL",
    "EXTERNAL_PAUSING",
    "FINAL_RELEASE",
    "_CRT_SECURE_NO_WARNINGS",
    "_WINDLL",
    "_HAS_AUTO_PTR_ETC=1",
    "_SILENCE_ALL_CXX17_DEPRECATION_WARNINGS",
    "VP_OUT_OF_PROCESS",
    "_SILENCE_STDEXT_HASH_DEPRECATION_WARNINGS",
    "_SILENCE_TR1_NAMESPACE_DEPRECATION_WARNING",
    "STRONG_ASSUMPTIONS",
    "NDEBUG",
    "VPRELEASE_ERRORMSG",
];

pub const STUB_SUPPRESS: &[&str] = &[
    "invalid-offsetof",
    "comment",
    "c++11-narrowing",
    "microsoft-include",
    "pragma-pack",
    "unused-function",
];

/// clang-cl on Windows reads `cl.exe`'s file version into `_MSC_VER` and `_MSC_FULL_VER`;
/// elsewhere it cannot and falls back to 19.33. Set it explicitly, everywhere (ADR-0023).
pub fn msc_version() -> String {
    format!("-fms-compatibility-version={MSVC_COMPATIBILITY_VERSION}")
}

/// clang-cl takes MSVC's spellings: C++23 is `/std:c++23preview`. `/std:c++23` is not
/// recognised - clang-cl warns "argument unused", compiles as C++14, yet still drops delayed
/// template parsing (measured with LLVM 23.1.5, before the move to the patch's 19.1.7).
pub fn std_flag(standard: CppStandard) -> &'static str {
    match standard {
        CppStandard::Cpp14 => "/std:c++14",
        CppStandard::Cpp20 => "/std:c++20",
        CppStandard::Cpp23 => "/std:c++23preview",
    }
}

/// What the newer standards need to compile the old code with its old meaning (ADR-0023):
/// `std::tr1` back, `std::byte` out of the way of Windows' `byte`, delayed template parsing
/// back (clang-cl drops it from C++20), and the allocator check off for a map in
/// `CvInfos.cpp` whose allocator type is wrong. None for C++14.
pub fn standard_switches(standard: CppStandard) -> &'static [&'static str] {
    match standard {
        CppStandard::Cpp14 => &[],
        CppStandard::Cpp20 | CppStandard::Cpp23 => &[
            "/D_HAS_TR1_NAMESPACE=1",
            "/D_HAS_STD_BYTE=0",
            "/Zc:twoPhase-",
            "/D_ENFORCE_MATCHING_ALLOCATORS=0",
        ],
    }
}

/// The 43-civilisation define, as the patch's `build_all.py --major-civs 43` puts it on the DLL
/// compile only.
pub const MAJOR_CIVS_DEFINE: &str = "MOD_GLOBAL_MAX_MAJOR_CIVS";

/// The system include folders as `/imsvc` flags: what `INCLUDE` holds on Windows, plus the case
/// aliases' folders last.
pub fn sys_include_args(dirs: &[PathBuf]) -> Vec<String> {
    dirs.iter()
        .map(|dir| format!("/imsvc{}", dir.display()))
        .collect()
}

/// The repeatability flags of every compile: the build's own folders mapped to fixed names
/// (longest first, so a folder inside another maps by its own name), no command line or
/// compilation folder in the debug records, and `/Brepro`. `__DATE__` and `__TIME__` come from
/// `SOURCE_DATE_EPOCH`, as LLVM 19.1.7 takes them.
pub fn repro_cl_args(maps: &[(&Path, &str)]) -> Vec<String> {
    let mut pairs: Vec<(String, &str)> = maps
        .iter()
        .map(|(path, name)| (path.display().to_string(), *name))
        .collect();
    // A stable sort by descending length, as the patch's `sorted(key=-len)`.
    pairs.sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
    let mut args: Vec<String> = pairs
        .into_iter()
        .map(|(path, name)| format!("/clang:-ffile-prefix-map={path}={name}"))
        .collect();
    args.extend([
        "/clang:-gno-codeview-command-line".to_owned(),
        "/clang:-fdebug-compilation-dir=VPBUILD".to_owned(),
        "/Brepro".to_owned(),
    ]);
    args
}

/// `-Xclang -object-file-name=<obj relative to out>`: the object's name in its own debug
/// records, independent of where the build folder is.
pub fn objname_args(object: &Path, out: &Path) -> Vec<String> {
    vec![
        "-Xclang".to_owned(),
        format!("-object-file-name={}", relative_path(object, out)),
    ]
}

/// What goes into the DLL compile besides the paths.
pub struct DllCompile<'a> {
    pub standard: CppStandard,
    pub source_root: &'a Path,
    /// The `gen` folder holding `commit_id.inc` and the overlay.
    pub generated: &'a Path,
    pub overlay: &'a Path,
    /// `Some("/DMOD_GLOBAL_MAX_MAJOR_CIVS=43")` for the 43-civ DLL.
    pub major_define: Option<String>,
    /// The marker defines this source has, in the release's order or [`MARKER_DEFINES`]'.
    pub marker_defines: Vec<String>,
    pub sys_include: &'a [PathBuf],
    /// The release's profile, for `build.py`'s `release-pgo` line.
    pub profile: Option<&'a Path>,
}

/// `build.py`'s `cl_args` for `release --shorten`, with the C++ standard's switches after the
/// marker defines and the system folders and MSVC version last.
pub fn dll_cl_args(compile: &DllCompile<'_>) -> Vec<String> {
    let mut args: Vec<String> = [
        "-m64",
        "-msse3",
        "/c",
        "/MD",
        "/GS",
        "/EHsc",
        "/fp:precise",
        "/Zc:wchar_t",
        "/Zi",
        "/FS",
        std_flag(compile.standard),
        "-ferror-limit=0",
        "-fdiagnostics-absolute-paths",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    args.extend(repro_cl_args(&[
        (compile.source_root, "VPSRC"),
        (compile.generated, "VPOUT"),
    ]));
    args.push("-vfsoverlay".to_owned());
    args.push(compile.overlay.display().to_string());
    args.extend(["/Ox", "/Ob2", "/Zo", "-flto"].map(String::from));
    args.extend(
        SHARED_PREDEFS
            .iter()
            .chain(RELEASE_PREDEFS)
            .map(|define| format!("/D{define}")),
    );
    if let Some(define) = &compile.major_define {
        args.push(define.clone());
    }
    args.extend(
        compile
            .marker_defines
            .iter()
            .map(|define| format!("/D{define}")),
    );
    args.extend(
        standard_switches(compile.standard)
            .iter()
            .map(|arg| (*arg).to_owned()),
    );
    args.extend(
        INCLUDE_DIRS
            .iter()
            .map(|dir| format!("/I{}", compile.source_root.join(dir).display())),
    );
    args.extend(CL_SUPPRESS.iter().map(|warning| format!("-Wno-{warning}")));
    args.extend(SHORTEN_ARGS.iter().map(|arg| (*arg).to_owned()));
    // `build.py`'s `pgo_cl_args` for `release-pgo`: the profile, and a warning for every
    // function it does not know, so that how well it fits can be counted.
    if let Some(profile) = compile.profile {
        args.push(format!("/clang:-fprofile-use={}", profile.display()));
        args.extend(["-mllvm", "-pgo-warn-missing-function"].map(String::from));
    }
    args.extend(sys_include_args(compile.sys_include));
    args.push(msc_version());
    args
}

/// `build_stubs.py`'s base flags: x64 `/MD`, no default library names in the objects.
pub fn stub_cl_base(sys_include: &[PathBuf]) -> Vec<String> {
    let mut args: Vec<String> = [
        "-m64",
        "/c",
        "/nologo",
        "/MD",
        "/Zl",
        "/GS",
        "/EHsc",
        "/fp:precise",
        "/Zc:wchar_t",
        "/Z7",
        "-fdiagnostics-absolute-paths",
        "/O2",
    ]
    .iter()
    .map(|arg| (*arg).to_owned())
    .collect();
    args.push(msc_version());
    args.extend(sys_include_args(sys_include));
    args
}

/// The stubs' C++ flags: always C++14 - the stubs stand in for libraries built with it, and
/// the patch builds them so whatever standard the DLL uses.
pub fn stub_cpp_args(source_root: &Path, sys_include: &[PathBuf]) -> Vec<String> {
    let mut args = stub_cl_base(sys_include);
    args.extend(["/std:c++14", "/W3", "/WX"].map(String::from));
    args.extend(STUB_PREDEFS.iter().map(|define| format!("/D{define}")));
    args.push("/external:W0".to_owned());
    // The DLL's include folders less its own, as external headers.
    args.extend(
        INCLUDE_DIRS[..INCLUDE_DIRS.len() - 1]
            .iter()
            .map(|dir| format!("/external:I{}", source_root.join(dir).display())),
    );
    args.push(format!(
        "/I{}",
        source_root.join(STUB_DIR).join("common").display()
    ));
    args.extend(STUB_SUPPRESS.iter().map(|warning| format!("-Wno-{warning}")));
    args
}

/// The `/TC` compile of a group's generated `__imp_` pointer file.
pub fn imp_pointer_args(sys_include: &[PathBuf]) -> Vec<String> {
    let mut args = stub_cl_base(sys_include);
    args.extend(["/TC", "/W3", "/WX"].map(String::from));
    args
}

/// The symbol of the profile marker, which `/INCLUDE` keeps through `/OPT:REF`.
pub const PROFILE_SYMBOL: &str = "vp_build_profile";

/// The generated C file of the profile marker and its object, in the DLL's `gen` folder.
pub const PROFILE_MARKER_C: &str = "vppgo.c";
pub const PROFILE_MARKER_OBJ: &str = "vppgo.obj";

/// `build.py`'s `profile_marker_source`: a DLL compiled with a profile carries a 96-byte data
/// section `.vppgo` naming the profile's SHA-256, where the patch's tools read which profile a
/// DLL was built from (`dll_profile`). The note after the hash names the installer where
/// `build.py` names itself.
pub fn profile_marker_source(profile_sha256: &str) -> String {
    format!(
        "/* Generated by the Civ 5 VP Installer, as tools/x64-dll/build.py does: a release DLL \
         built from the PGO profile below. */\n\
         #pragma section(\".vppgo\", read)\n\
         __declspec(allocate(\".vppgo\")) const char {PROFILE_SYMBOL}[96] = \
         \"VP-BUILD-PROFILE={} (installer)\";\n",
        profile_sha256.to_ascii_lowercase()
    )
}

/// `build.py`'s `_compile_gen_c` line for the marker, run in the `gen` folder with relative
/// names so the object repeats across folders.
pub fn profile_marker_cl_args() -> Vec<String> {
    [
        "-m64",
        "/c",
        "/Brepro",
        "/GS-",
        "/clang:-gno-codeview-command-line",
        "/clang:-fdebug-compilation-dir=VPBUILD",
        "/Zl",
        PROFILE_MARKER_C,
        "/Fovppgo.obj",
    ]
    .map(String::from)
    .to_vec()
}

/// The inputs of the link, all relative to the DLL's build folder.
pub struct Link<'a> {
    pub out: &'a Path,
    /// The PCH's object, then every source's, in source-list order.
    pub objects: &'a [PathBuf],
    /// The profile marker's object, for a DLL compiled with a profile (`release-pgo`).
    pub profile_marker: Option<&'a Path>,
    /// The stub and import libraries, sorted by path.
    pub libraries: &'a [PathBuf],
}

/// `build.py`'s release link line as a response file: one argument per line, paths quoted
/// and relative to the build folder the linker runs in.
pub fn link_response(link: &Link<'_>) -> String {
    let relative = |path: &Path| format!("\"{}\"", relative_path(path, link.out));
    let dll = link.out.join(format!("{CORE_DLL}.dll"));
    let mut lines = vec![
        format!("/OUT:{}", relative(&dll)),
        format!("/PDB:{}", relative(&dll.with_extension("pdb"))),
        format!("/MAP:{}", relative(&dll.with_extension("map"))),
        format!("/IMPLIB:{}", relative(&dll.with_extension("lib"))),
        "/MACHINE:X64".to_owned(),
        "/DLL".to_owned(),
        "/DEBUG".to_owned(),
        "/LTCG".to_owned(),
        "/DYNAMICBASE".to_owned(),
        "/NXCOMPAT".to_owned(),
        "/SUBSYSTEM:WINDOWS".to_owned(),
        "/MANIFEST:EMBED".to_owned(),
        "/ERRORLIMIT:0".to_owned(),
        format!("/DEF:{}", relative(&link.out.join("CvGameCoreDLL.def"))),
    ];
    lines.extend(repro_link());
    lines.extend(["/OPT:REF", "/OPT:ICF"].map(String::from));
    lines.extend(LTO_DETERMINISM_LINK.iter().map(|arg| (*arg).to_owned()));
    if link.profile_marker.is_some() {
        lines.push(format!("/INCLUDE:{PROFILE_SYMBOL}"));
    }
    lines.extend(link.objects.iter().map(|object| relative(object)));
    lines.extend(link.profile_marker.map(relative));
    lines.extend(link.libraries.iter().map(|library| relative(library)));
    lines.extend(DEFAULT_LIBS.iter().map(|lib| (*lib).to_owned()));
    lines.push(String::new());
    lines.join("\n")
}

/// `path` relative to `base`, `/`-separated - `os.path.relpath`, for paths the build made
/// inside one folder or a sibling of it.
pub fn relative_path(path: &Path, base: &Path) -> String {
    let path: Vec<_> = path.components().collect();
    let base: Vec<_> = base.components().collect();
    let common = path
        .iter()
        .zip(&base)
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<String> = std::iter::repeat_n("..".to_owned(), base.len() - common).collect();
    parts.extend(
        path[common..]
            .iter()
            .map(|part| part.as_os_str().to_string_lossy().into_owned()),
    );
    if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn compile_args(standard: CppStandard, major: Option<&str>) -> Vec<String> {
        dll_cl_args(&DllCompile {
            standard,
            source_root: Path::new("/src"),
            generated: Path::new("/build/dll/gen"),
            overlay: Path::new("/build/dll/gen/vfsoverlay.yaml"),
            major_define: major.map(String::from),
            marker_defines: ["VP64_HIDDEN_EMBARK", "VP64_RENDER_EVENTS"].map(String::from).to_vec(),
            sys_include: &[PathBuf::from("/sys/msvc/include"), PathBuf::from("/b/case")],
            profile: None,
        })
    }

    /// `build.py`'s `release-pgo` line: the release line with the profile and the warning that
    /// counts the functions it does not know, after the patch's own flags and before the
    /// system folders this build adds.
    #[test]
    fn a_profile_makes_the_release_pgo_line() {
        let plain = compile_args(CppStandard::Cpp14, None);
        let with_profile = dll_cl_args(&DllCompile {
            standard: CppStandard::Cpp14,
            source_root: Path::new("/src"),
            generated: Path::new("/build/dll/gen"),
            overlay: Path::new("/build/dll/gen/vfsoverlay.yaml"),
            major_define: None,
            marker_defines: ["VP64_HIDDEN_EMBARK", "VP64_RENDER_EVENTS"].map(String::from).to_vec(),
            sys_include: &[PathBuf::from("/sys/msvc/include"), PathBuf::from("/b/case")],
            profile: Some(Path::new("/store/vp64-8459e414d.profdata")),
        });
        let added = [
            "/clang:-fprofile-use=/store/vp64-8459e414d.profdata",
            "-mllvm",
            "-pgo-warn-missing-function",
        ];
        let at = with_profile.iter().position(|arg| arg == added[0]).unwrap();
        assert_eq!(&with_profile[at..at + 3], added);
        assert!(with_profile[at + 3].starts_with("/imsvc"), "{}", with_profile[at + 3]);
        let without: Vec<String> = with_profile
            .iter()
            .filter(|arg| !added.contains(&arg.as_str()))
            .cloned()
            .collect();
        assert_eq!(without, plain);
    }

    /// A command line as the reference's log, written on Linux, has it: a folder joined to
    /// another on Windows has the separator of Windows, which the compiler reads as the same.
    fn slashed(args: &[String]) -> Vec<String> {
        args.iter().map(|arg| arg.replace('\\', "/")).collect()
    }

    /// The reference's own command line for C++14, as its compile log has it, with the paths
    /// shortened.
    #[test]
    fn the_cpp14_line_is_the_references() {
        let expected = "-m64 -msse3 /c /MD /GS /EHsc /fp:precise /Zc:wchar_t /Zi /FS /std:c++14 \
            -ferror-limit=0 -fdiagnostics-absolute-paths \
            /clang:-ffile-prefix-map=/build/dll/gen=VPOUT /clang:-ffile-prefix-map=/src=VPSRC \
            /clang:-gno-codeview-command-line /clang:-fdebug-compilation-dir=VPBUILD /Brepro \
            -vfsoverlay /build/dll/gen/vfsoverlay.yaml \
            /Ox /Ob2 /Zo -flto /DFXS_IS_DLL /DWIN32 /D_WINDOWS /D_USRDLL /DEXTERNAL_PAUSING \
            /DCVGAMECOREDLL_EXPORTS /DFINAL_RELEASE /D_CRT_SECURE_NO_WARNINGS /D_WINDLL \
            /D_HAS_AUTO_PTR_ETC=1 /D_SILENCE_ALL_CXX17_DEPRECATION_WARNINGS /DVP_OUT_OF_PROCESS \
            /DSTRONG_ASSUMPTIONS /DNDEBUG /DVPRELEASE_ERRORMSG /DVP64_HIDDEN_EMBARK \
            /DVP64_RENDER_EVENTS /I/src/CvWorldBuilderMap/include \
            /I/src/CvGameCoreDLLUtil/include /I/src/CvLocalization/include \
            /I/src/CvGameDatabase/include /I/src/FirePlace/include \
            /I/src/FirePlace/include/FireWorks /I/src/ThirdPartyLibs/Lua51/include \
            /I/src/CvGameCoreDLL_Expansion2 -Wno-invalid-offsetof \
            -Wno-tautological-constant-out-of-range-compare -Wno-comment \
            -Wno-enum-constexpr-conversion -Wno-c++11-narrowing -Wshorten-64-to-32 -Xclang \
            -fno-diagnostics-use-presumed-location /imsvc/sys/msvc/include /imsvc/b/case \
            -fms-compatibility-version=19.43.34808";
        let expected: Vec<&str> = expected.split_whitespace().collect();
        assert_eq!(slashed(&compile_args(CppStandard::Cpp14, None)), expected);
    }

    #[test]
    fn the_newer_standards_add_the_four_switches_after_the_marker_defines() {
        for (standard, flag) in [
            (CppStandard::Cpp20, "/std:c++20"),
            (CppStandard::Cpp23, "/std:c++23preview"),
        ] {
            let args = compile_args(standard, None);
            assert_eq!(args[10], flag);
            let at = args
                .iter()
                .position(|arg| arg == "/DVP64_RENDER_EVENTS")
                .unwrap();
            assert_eq!(
                &args[at + 1..at + 5],
                [
                    "/D_HAS_TR1_NAMESPACE=1",
                    "/D_HAS_STD_BYTE=0",
                    "/Zc:twoPhase-",
                    "/D_ENFORCE_MATCHING_ALLOCATORS=0"
                ]
            );
            assert!(args[at + 5].starts_with("/I"));
        }
        assert!(standard_switches(CppStandard::Cpp14).is_empty());
        assert!(
            !compile_args(CppStandard::Cpp14, None)
                .iter()
                .any(|arg| arg.contains("twoPhase"))
        );
    }

    /// The patch's `cl_args`: the major define right after the configuration's defines.
    #[test]
    fn the_43_civ_define_follows_the_release_defines() {
        let args = compile_args(
            CppStandard::Cpp14,
            Some("/DMOD_GLOBAL_MAX_MAJOR_CIVS=43"),
        );
        let at = args
            .iter()
            .position(|arg| arg == "/DVPRELEASE_ERRORMSG")
            .unwrap();
        assert_eq!(args[at + 1], "/DMOD_GLOBAL_MAX_MAJOR_CIVS=43");
        assert_eq!(args[at + 2], "/DVP64_HIDDEN_EMBARK");
    }

    #[test]
    fn the_stub_line_is_build_stubs_release() {
        let args = stub_cpp_args(Path::new("/src"), &[PathBuf::from("/sys/inc")]);
        let expected = "-m64 /c /nologo /MD /Zl /GS /EHsc /fp:precise /Zc:wchar_t /Z7 \
            -fdiagnostics-absolute-paths /O2 -fms-compatibility-version=19.43.34808 \
            /imsvc/sys/inc /std:c++14 /W3 /WX /DFXS_IS_DLL /DWIN32 /D_WINDOWS /D_USRDLL \
            /DEXTERNAL_PAUSING /DFINAL_RELEASE /D_CRT_SECURE_NO_WARNINGS /D_WINDLL \
            /D_HAS_AUTO_PTR_ETC=1 /D_SILENCE_ALL_CXX17_DEPRECATION_WARNINGS /DVP_OUT_OF_PROCESS \
            /D_SILENCE_STDEXT_HASH_DEPRECATION_WARNINGS \
            /D_SILENCE_TR1_NAMESPACE_DEPRECATION_WARNING /DSTRONG_ASSUMPTIONS /DNDEBUG \
            /DVPRELEASE_ERRORMSG /external:W0 /external:I/src/CvWorldBuilderMap/include \
            /external:I/src/CvGameCoreDLLUtil/include /external:I/src/CvLocalization/include \
            /external:I/src/CvGameDatabase/include /external:I/src/FirePlace/include \
            /external:I/src/FirePlace/include/FireWorks \
            /external:I/src/ThirdPartyLibs/Lua51/include \
            /I/src/64bit/tools/x64-dll/closedlib-stubs/common -Wno-invalid-offsetof \
            -Wno-comment -Wno-c++11-narrowing -Wno-microsoft-include -Wno-pragma-pack \
            -Wno-unused-function";
        let expected: Vec<&str> = expected.split_whitespace().collect();
        assert_eq!(slashed(&args), expected);
        let imp = imp_pointer_args(&[]);
        assert_eq!(&imp[imp.len() - 3..], ["/TC", "/W3", "/WX"]);
    }

    #[test]
    fn prefix_maps_go_longest_first() {
        let args = repro_cl_args(&[
            (Path::new("/a"), "VPSRC"),
            (Path::new("/a/out"), "VPOUT"),
            (Path::new("/a/64bit"), "VPREPO"),
        ]);
        assert_eq!(
            &args[..3],
            [
                "/clang:-ffile-prefix-map=/a/64bit=VPREPO",
                "/clang:-ffile-prefix-map=/a/out=VPOUT",
                "/clang:-ffile-prefix-map=/a=VPSRC",
            ]
        );
        assert_eq!(args.last().map(String::as_str), Some("/Brepro"));
    }

    /// `release-pgo`'s link: the marker's symbol kept with `/INCLUDE` before the objects, its
    /// object after them, and nothing else moved.
    #[test]
    fn a_profile_marker_is_kept_in_the_link() {
        let out = Path::new("/b/dll");
        let objects = [out.join("obj/CvGameCoreDLL_Expansion2/_precompile.obj")];
        let libraries = [Path::new("/b/stubs/FLua.lib").to_path_buf()];
        let marker = out.join("gen/vppgo.obj");
        let link = |profile_marker| {
            link_response(&Link {
                out,
                objects: &objects,
                profile_marker,
                libraries: &libraries,
            })
        };
        let plain = link(None);
        let with_marker = link(Some(marker.as_path()));
        let lines: Vec<&str> = with_marker.lines().collect();
        let include = lines.iter().position(|line| *line == "/INCLUDE:vp_build_profile").unwrap();
        assert_eq!(lines[include - 1], "/mllvm:-dse-memoryssa-scanlimit=1000");
        assert_eq!(lines[include + 1], "\"obj/CvGameCoreDLL_Expansion2/_precompile.obj\"");
        assert_eq!(lines[include + 2], "\"gen/vppgo.obj\"");
        assert_eq!(lines[include + 3], "\"../stubs/FLua.lib\"");
        let without: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|line| !line.contains("vp_build_profile") && !line.contains("vppgo"))
            .collect();
        assert_eq!(without, plain.lines().collect::<Vec<_>>());
    }

    /// The marker's text is what the patch's `dll_profile` reads: the hash after the `=`, up
    /// to the first space, in an array of 96 bytes.
    #[test]
    fn the_profile_marker_names_the_profiles_hash() {
        let sha = "8FE13CFB6407A12F9C4BF51BE79CC39965E76CB8D75435B87CD8D5918D86D0CA";
        let source = profile_marker_source(sha);
        let text = format!("\"VP-BUILD-PROFILE={} (installer)\"", sha.to_ascii_lowercase());
        assert!(source.contains(&text), "{source}");
        assert!(text.len() - 2 < 96);
        assert!(source.contains("#pragma section(\".vppgo\", read)"));
        assert!(source.contains("const char vp_build_profile[96]"));
        assert_eq!(
            profile_marker_cl_args().join(" "),
            "-m64 /c /Brepro /GS- /clang:-gno-codeview-command-line \
             /clang:-fdebug-compilation-dir=VPBUILD /Zl vppgo.c /Fovppgo.obj"
        );
    }

    #[test]
    fn the_link_line_is_the_references() {
        let out = Path::new("/b/dll");
        let response = link_response(&Link {
            out,
            objects: &[
                out.join("obj/CvGameCoreDLL_Expansion2/_precompile.obj"),
                out.join("obj/CvGameCoreDLL_Expansion2/CvUnit.obj"),
            ],
            profile_marker: None,
            libraries: &[Path::new("/b/stubs/FLua.lib").to_path_buf()],
        });
        let lines: Vec<&str> = response.lines().collect();
        assert_eq!(
            lines,
            [
                "/OUT:\"CvGameCore_Expansion2.dll\"",
                "/PDB:\"CvGameCore_Expansion2.pdb\"",
                "/MAP:\"CvGameCore_Expansion2.map\"",
                "/IMPLIB:\"CvGameCore_Expansion2.lib\"",
                "/MACHINE:X64",
                "/DLL",
                "/DEBUG",
                "/LTCG",
                "/DYNAMICBASE",
                "/NXCOMPAT",
                "/SUBSYSTEM:WINDOWS",
                "/MANIFEST:EMBED",
                "/ERRORLIMIT:0",
                "/DEF:\"CvGameCoreDLL.def\"",
                "/Brepro",
                "/PDBALTPATH:%_PDB%",
                "/PDBSOURCEPATH:C:\\vpbuild",
                "/OPT:REF",
                "/OPT:ICF",
                "/mllvm:-dse-memoryssa-scanlimit=1000",
                "\"obj/CvGameCoreDLL_Expansion2/_precompile.obj\"",
                "\"obj/CvGameCoreDLL_Expansion2/CvUnit.obj\"",
                "\"../stubs/FLua.lib\"",
                "winmm.lib",
                "kernel32.lib",
                "user32.lib",
                "gdi32.lib",
                "winspool.lib",
                "comdlg32.lib",
                "advapi32.lib",
                "shell32.lib",
                "ole32.lib",
                "oleaut32.lib",
                "uuid.lib",
                "odbc32.lib",
                "odbccp32.lib",
            ]
        );
    }

    #[test]
    fn relative_paths_are_relpaths() {
        assert_eq!(relative_path(Path::new("/b/dll/x.obj"), Path::new("/b/dll")), "x.obj");
        assert_eq!(relative_path(Path::new("/b/stubs/a.lib"), Path::new("/b/dll")), "../stubs/a.lib");
        assert_eq!(relative_path(Path::new("/b/dll"), Path::new("/b/dll")), ".");
    }
}
