//! The real 64-bit DLL build: the real 64-bit toolchain bootstrap, the real patch source, the
//! real compile and full-LTO link (ADR-0023).
//!
//! `#[ignore]`d, never deleted: the fast suite proves the orchestration against a fake compiler
//! and the readers against fixtures; only this proves that the pinned LLVM 19.1.7, Microsoft's
//! runtime and SDK as the installer lays them out, the transcribed flags and the stubs together
//! produce a DLL the patch's server accepts.
//!
//! ```bash
//! CIV5VP_PATCH64_SOURCE=/path/to/the/patch/source \
//! CIV5VP_PATCH64_RUNTIME=/path/to/the/pack/VP64 \
//! [CIV5VP_TOOLCHAIN_CACHE=/path/to/a/toolchain/cache] \
//! [CIV5VP_PATCH64_REFERENCE=/path/to/another/build/CvGameCore_Expansion2.dll] \
//! [CIV5VP_PATCH64_STD=c++14|c++20|c++23] [CIV5VP_PATCH64_43CIVS=1] [CIV5VP_PATCH64_JOBS=4] \
//!   nice -n 19 cargo test --release -p civ5vp-toolchain --test real_patch64_build \
//!     -- --ignored --nocapture --test-threads 1
//! ```
//!
//! `CIV5VP_PATCH64_SOURCE` is what the Source Provider's `materialize_patch64_source` writes (or
//! a full checkout of the patch's fork at the release's tag); `CIV5VP_PATCH64_RUNTIME` is the
//! release's pack folder holding `CvGameCore_Expansion2_x64.dll` and its three runtime DLLs.
//! With an empty Toolchain Cache the bootstrap downloads about 1.6 GB first (0.8 GB on
//! Windows). The link then takes 5 to 10 minutes on one thread and up to 8 GB of memory.
//!
//! The build checks itself against the release's DLL before it returns (exports equal,
//! database imports a subset); this test reports what it built, and with
//! `CIV5VP_PATCH64_REFERENCE` compares it with another build - a DLL of a different LLVM is not
//! byte-equal, so it compares what the server reads: exports, imports, and size.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Instant;

use civ5vp_core::{
    CppStandard, FortyThreeCivs, Patch64BuildRequest, ProgressReporter, ToolchainRunner,
};
use civ5vp_toolchain::BootstrappedToolchain;
use sha2::{Digest, Sha256};

fn required(variable: &str) -> PathBuf {
    match std::env::var_os(variable) {
        Some(path) => PathBuf::from(path),
        None => panic!("set {variable} (see this file's header)"),
    }
}

fn cache_root() -> PathBuf {
    match std::env::var_os("CIV5VP_TOOLCHAIN_CACHE") {
        Some(path) => PathBuf::from(path),
        None => PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("toolchain-bootstrap"),
    }
}

fn standard() -> CppStandard {
    match std::env::var("CIV5VP_PATCH64_STD").as_deref() {
        Ok("c++20") => CppStandard::Cpp20,
        Ok("c++23") => CppStandard::Cpp23,
        _ => CppStandard::Cpp14,
    }
}

/// What the comparison reads off a PE32+ image: exports, and imports by DLL.
struct Image {
    exports: BTreeSet<String>,
    imports: BTreeMap<String, BTreeSet<String>>,
}

fn u16_at(bytes: &[u8], at: usize) -> usize {
    u16::from_le_bytes([bytes[at], bytes[at + 1]]) as usize
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn read_image(bytes: &[u8]) -> Image {
    assert_eq!(&bytes[..2], b"MZ");
    let pe = u32_at(bytes, 0x3c) as usize;
    assert_eq!(&bytes[pe..pe + 4], b"PE\0\0");
    assert_eq!(u16_at(bytes, pe + 4), 0x8664, "machine AMD64");
    assert_ne!(u16_at(bytes, pe + 22) & 0x2000, 0, "a DLL");
    let optional = pe + 24;
    assert_eq!(u16_at(bytes, optional), 0x20b, "PE32+");
    let sections_at = optional + u16_at(bytes, pe + 20);
    let sections: Vec<(u32, u32, u32)> = (0..u16_at(bytes, pe + 6))
        .map(|i| {
            let entry = sections_at + i * 40;
            (u32_at(bytes, entry + 12), u32_at(bytes, entry + 8), u32_at(bytes, entry + 20))
        })
        .collect();
    let offset = |rva: u32| -> usize {
        let (va, _, raw) = sections
            .iter()
            .find(|(va, size, _)| rva >= *va && rva < va + size)
            .unwrap_or_else(|| panic!("RVA {rva:#x} in no section"));
        (rva - va + raw) as usize
    };
    let string = |rva: u32| -> String {
        let at = offset(rva);
        let end = bytes[at..].iter().position(|b| *b == 0).unwrap();
        String::from_utf8_lossy(&bytes[at..at + end]).into_owned()
    };
    let directory = |index: usize| u32_at(bytes, optional + 112 + index * 8);

    let mut exports = BTreeSet::new();
    let table = directory(0);
    if table != 0 {
        let names = u32_at(bytes, offset(table + 32));
        for i in 0..u32_at(bytes, offset(table + 24)) {
            exports.insert(string(u32_at(bytes, offset(names + i * 4))));
        }
    }
    let mut imports: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut descriptor = directory(1);
    while descriptor != 0 && u32_at(bytes, offset(descriptor + 12)) != 0 {
        let dll = string(u32_at(bytes, offset(descriptor + 12))).to_ascii_lowercase();
        let mut thunk = u32_at(bytes, offset(descriptor));
        let names = imports.entry(dll).or_default();
        loop {
            let at = offset(thunk);
            let value = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
            if value == 0 {
                break;
            }
            if value & (1 << 63) == 0 {
                names.insert(string(value as u32 + 2));
            } else {
                names.insert(format!("#{}", value & 0xFFFF));
            }
            thunk += 8;
        }
        descriptor += 20;
    }
    Image { exports, imports }
}

/// Bootstrap (or reuse) the 64-bit toolchain and build the patch's DLL through the
/// `ToolchainRunner` boundary; the build's own check against the release's DLL must pass.
#[test]
#[ignore = "needs CIV5VP_PATCH64_SOURCE, CIV5VP_PATCH64_RUNTIME and a set-up or 1.6 GB-downloadable Toolchain Cache"]
fn the_real_patch64_dll_builds_and_matches_the_release() {
    let source_root = required("CIV5VP_PATCH64_SOURCE");
    let runtime_dir = required("CIV5VP_PATCH64_RUNTIME");
    let jobs = std::env::var("CIV5VP_PATCH64_JOBS")
        .ok()
        .and_then(|jobs| jobs.parse().ok())
        .unwrap_or(4);
    let output_dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("real-patch64-build");
    fs::create_dir_all(&output_dir).unwrap();
    let output_path = output_dir.join("CvGameCore_Expansion2_x64.dll");
    let _ = fs::remove_file(&output_path);

    let runner = BootstrappedToolchain::new(cache_root()).with_patch64_jobs(jobs);
    println!("toolchain {}", runner.patch64_toolchain_identity());
    let (sender, receiver) = mpsc::channel::<civ5vp_core::ProgressEvent>();
    let started = Instant::now();
    let printer = std::thread::spawn(move || {
        for event in receiver {
            println!("[{:>7.1}s] {}", started.elapsed().as_secs_f64(), event.message);
        }
    });
    let progress = ProgressReporter::to_channel(sender);

    let bootstrap_started = Instant::now();
    if let Err(error) = runner.bootstrap_patch64(&progress) {
        panic!("{}\n  detail: {}", error.message(), error.detail());
    }
    let bootstrap = bootstrap_started.elapsed();

    let request = Patch64BuildRequest {
        source_root,
        runtime_dir: runtime_dir.clone(),
        forty_three_civs: if std::env::var_os("CIV5VP_PATCH64_43CIVS").is_some() {
            FortyThreeCivs::Enabled
        } else {
            FortyThreeCivs::Disabled
        },
        mods: None,
        cpp_standard: standard(),
        profile: std::env::var_os("CIV5VP_PATCH64_PROFILE").map(PathBuf::from),
        marker_defines: None,
        output_path: output_path.clone(),
    };
    let build_started = Instant::now();
    let result = runner.build_patch64_dll(&request, &progress);
    let build = build_started.elapsed();
    drop(progress);
    let _ = printer.join();
    if let Err(error) = result {
        panic!("{}\n  detail: {}", error.message(), error.detail());
    }

    let built = fs::read(&output_path).unwrap();
    println!(
        "bootstrap {bootstrap:?}, build {build:?}; {} bytes, sha256 {:x}",
        built.len(),
        Sha256::digest(&built)
    );
    let ours = read_image(&built);
    let release = read_image(&fs::read(runtime_dir.join("CvGameCore_Expansion2_x64.dll")).unwrap());
    assert_eq!(ours.exports, release.exports);
    assert!(ours.exports.contains("DllGetOutOfProcessInterfaceVersion"));
    assert!(ours.exports.contains("DllGetGameContext"));
    let database = "cvgamedatabase_x64.dll";
    assert!(ours.imports[database].is_subset(&release.imports[database]));
    for (dll, names) in &ours.imports {
        println!("  imports {dll}: {}", names.len());
    }

    if let Some(reference) = std::env::var_os("CIV5VP_PATCH64_REFERENCE") {
        let reference_bytes = fs::read(&reference).unwrap();
        let theirs = read_image(&reference_bytes);
        println!(
            "reference {}: {} bytes, sha256 {:x}",
            PathBuf::from(&reference).display(),
            reference_bytes.len(),
            Sha256::digest(&reference_bytes)
        );
        assert_eq!(ours.exports, theirs.exports, "exports equal to the reference build's");
        let dlls: BTreeSet<&String> = ours.imports.keys().chain(theirs.imports.keys()).collect();
        for dll in dlls {
            let empty = BTreeSet::new();
            let a = ours.imports.get(dll).unwrap_or(&empty);
            let b = theirs.imports.get(dll).unwrap_or(&empty);
            println!(
                "  {dll}: ours {}, reference {}, only ours {:?}, only reference {:?}",
                a.len(),
                b.len(),
                a.difference(b).collect::<Vec<_>>(),
                b.difference(a).collect::<Vec<_>>()
            );
        }
        assert_eq!(
            ours.imports.get(database),
            theirs.imports.get(database),
            "the same database imports as the reference build"
        );
    }
}
