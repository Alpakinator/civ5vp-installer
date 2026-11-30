use super::*;
use crate::download::Transfer;
use crate::pinned::PinnedDownload;
use crate::test_fixtures;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

#[test]
fn only_the_driver_the_linker_and_the_builtin_headers_are_kept() {
    for kept in [
        "bin/clang-cl",
        "bin/clang",
        "bin/clang-19",
        "bin/lld-link",
        "bin/lld",
        "bin/clang-cl.exe",
        "bin/lld-link.exe",
        "lib/clang/19/include/stddef.h",
        "lib/clang/19/include/sanitizer/asan_interface.h",
    ] {
        assert!(is_kept(kept), "{kept}");
    }
    for dropped in [
        "bin/flang-19",
        "bin/clang-tidy",
        "bin/llvm-lib",
        "bin/clang.exe",
        "lib/clang/19/lib/x86_64-unknown-linux-gnu/libclang_rt.asan.a",
        "lib/clang/19/include",
        "lib/clang/18/include/stddef.h",
        "lib/libLTO.so.19.1",
        "include/llvm/ADT/APInt.h",
    ] {
        assert!(!is_kept(dropped), "{dropped}");
    }
}

#[test]
fn the_identity_names_the_three_pinned_versions() {
    assert_eq!(identity(), "llvm-19.1.7+msvc-14.43.34808+sdk-10.0.26100");
}

#[test]
fn a_cache_counts_only_once_marked_and_only_for_this_identity() {
    let dir = tempfile::tempdir().unwrap();
    let cache = X64Cache::inside(dir.path());
    assert_eq!(cache.root(), dir.path().join("x64"));
    assert!(cache.installed().is_none());

    fs::create_dir_all(cache.llvm_root()).unwrap();
    fs::create_dir_all(cache.sysroot()).unwrap();
    assert!(cache.installed().is_none(), "no marker yet");

    let marked = cache.mark_complete().unwrap();
    assert_eq!(cache.installed(), Some(marked));

    fs::write(cache.root().join(MARKER), "llvm-23.1.6+msvc-14.43.34808+sdk-10.0.26100 layout-1")
        .unwrap();
    assert!(cache.installed().is_none(), "another identity");
}

#[test]
fn discarding_partial_state_keeps_the_downloads() {
    let dir = tempfile::tempdir().unwrap();
    let cache = X64Cache::inside(dir.path());
    fs::create_dir_all(cache.llvm_root().join("bin")).unwrap();
    fs::create_dir_all(cache.sysroot().join("msvc")).unwrap();
    fs::create_dir_all(cache.downloads_dir()).unwrap();
    fs::write(cache.downloads_dir().join("x.cab"), b"cab").unwrap();
    cache.mark_complete().unwrap();

    cache.discard_partial_state().unwrap();

    assert!(cache.installed().is_none());
    assert!(!cache.llvm_root().exists());
    assert!(!cache.sysroot().exists());
    assert!(cache.downloads_dir().join("x.cab").exists());
}

#[test]
fn the_first_run_sentence_names_the_size_and_goes_once_set_up() {
    let dir = tempfile::tempdir().unwrap();
    let cache = X64Cache::inside(dir.path());
    let sentence = first_run_expectation(&cache).unwrap();
    assert!(sentence.contains("GB"), "{sentence}");
    assert!(sentence.contains("one time"), "{sentence}");

    fs::create_dir_all(cache.llvm_root()).unwrap();
    fs::create_dir_all(cache.sysroot()).unwrap();
    cache.mark_complete().unwrap();
    assert_eq!(first_run_expectation(&cache), None);
}

// ---- the whole bootstrap, against artifacts built here ----

/// Serves URLs out of memory and counts requests.
#[derive(Clone, Default)]
struct FakeInternet {
    bodies: BTreeMap<String, Vec<u8>>,
    requests: Arc<Mutex<usize>>,
}

impl FakeInternet {
    fn requests(&self) -> usize {
        self.requests.lock().map(|count| *count).unwrap_or(0)
    }
}

impl ByteSource for FakeInternet {
    fn open(&self, url: &str, offset: u64) -> Result<Transfer, ToolchainError> {
        if let Ok(mut count) = self.requests.lock() {
            *count += 1;
        }
        let Some(body) = self.bodies.get(url) else {
            return Err(ToolchainError::new("Not found.", format!("no body for {url}")));
        };
        let start = offset.min(body.len() as u64);
        Ok(Transfer {
            start,
            total: Some(body.len() as u64),
            body: Box::new(Cursor::new(body[start as usize..].to_vec())),
        })
    }
}

fn pin(internet: &mut FakeInternet, file_name: &str, body: Vec<u8>) -> PinnedDownload {
    let url = format!("https://example.invalid/{file_name}");
    let sha256 = format!("{:x}", Sha256::digest(&body));
    let pinned = PinnedDownload {
        file_name: Box::leak(file_name.to_owned().into_boxed_str()),
        url: Box::leak(url.clone().into_boxed_str()),
        sha256: Box::leak(sha256.into_boxed_str()),
        approximate_bytes: body.len() as u64,
    };
    internet.bodies.insert(url, body);
    pinned
}

/// A tar.xz shaped like the LLVM release: the tools, the builtin headers, and things the
/// filter has to drop.
fn llvm_archive(root: &str) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    let mut add = |name: &str, content: &[u8]| {
        let mut header = tar::Header::new_gnu();
        header.set_size(content.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder
            .append_data(&mut header, format!("{root}/{name}"), content)
            .unwrap();
    };
    let (clang, lld) = if cfg!(windows) {
        ("bin/clang-cl.exe", "bin/lld-link.exe")
    } else {
        ("bin/clang-cl", "bin/lld-link")
    };
    add(clang, b"driver");
    add(lld, b"linker");
    add("bin/flang-19", b"fortran");
    add("lib/clang/19/include/stddef.h", b"builtin");
    add("lib/clang/19/include/intrin.h", b"builtin");
    add("lib/libLTO.so.19.1", b"shared");
    let tar_bytes = builder.into_inner().unwrap();
    let mut compressed = Vec::new();
    lzma_rs::xz_compress(&mut tar_bytes.as_slice(), &mut compressed).unwrap();
    compressed
}

/// One SDK MSI with one cabinet holding `files` (`(path under Windows Kits/10, contents)`),
/// and a second cabinet named in its `Media` table that is not pinned - its file must be
/// skipped, not missed.
fn sdk_msi(
    internet: &mut FakeInternet,
    name: &str,
    files: &[(&'static str, &'static str, &'static [u8])],
) -> PinnedMsi {
    use test_fixtures::package::{DirectoryRow, FileRow};
    let mut directories = vec![
        DirectoryRow {
            key: "TARGETDIR",
            parent: "",
            default_dir: "SourceDir",
        },
        DirectoryRow {
            key: "KITS",
            parent: "TARGETDIR",
            default_dir: "WinKits|Windows Kits",
        },
        DirectoryRow {
            key: "TEN",
            parent: "KITS",
            default_dir: "10",
        },
    ];
    let mut components = Vec::new();
    let mut rows = Vec::new();
    let mut payload: Vec<(&str, &[u8])> = Vec::new();
    for (index, (directory, file_name, contents)) in files.iter().enumerate() {
        // One directory chain per file: `Include/10.0.26100.0/um` and so on.
        let mut parent = "TEN";
        let mut path_key = String::new();
        for part in directory.split('/') {
            path_key.push_str(part);
            path_key.push('_');
            let key: &'static str = Box::leak(format!("D{index}_{path_key}").into_boxed_str());
            directories.push(DirectoryRow {
                key,
                parent,
                default_dir: Box::leak(part.to_owned().into_boxed_str()),
            });
            parent = key;
        }
        let component: &'static str = Box::leak(format!("C{index}").into_boxed_str());
        components.push((component, parent));
        let key: &'static str = Box::leak(format!("F{index}").into_boxed_str());
        rows.push(FileRow {
            key,
            file_name,
            component,
            sequence: index as i32 + 1,
        });
        payload.push((key, contents));
    }
    // The unpinned cabinet takes one more sequence number than there are files.
    let unpinned_key: &'static str = "Funpinned";
    rows.push(FileRow {
        key: unpinned_key,
        file_name: "skipped.h",
        component: components[0].0,
        sequence: files.len() as i32 + 1,
    });
    let cab_name: &'static str = Box::leak(format!("{name}.cab").into_boxed_str());
    let media = vec![
        (files.len() as i32, cab_name),
        (files.len() as i32 + 1, "unpinned.cab"),
    ];
    let msi_bytes = test_fixtures::package::build(&directories, &components, &rows, &media);
    let cab_bytes = test_fixtures::cabinet::build(&payload);
    let msi = pin(internet, &format!("{name}.msi"), msi_bytes);
    let cab = pin(internet, cab_name, cab_bytes);
    PinnedMsi {
        msi,
        cabs: Box::leak(vec![cab].into_boxed_slice()),
        label: "test SDK part",
    }
}

struct Fixture {
    internet: FakeInternet,
    llvm: PinnedLlvm,
    vsixes: &'static [PinnedVsix],
    msis: &'static [PinnedMsi],
}

fn fixture() -> Fixture {
    let mut internet = FakeInternet::default();
    let llvm = PinnedLlvm {
        download: pin(&mut internet, "llvm.tar.xz", llvm_archive("llvm-root")),
        archive_root: "llvm-root",
    };
    let headers = test_fixtures::zip::build(&[
        ("Contents/VC/Tools/MSVC/14.43.34808/include/vector", b"#include <yvals_core.h>\n", true),
        ("Contents/VC/Tools/MSVC/14.43.34808/include/yvals_core.h", b"#pragma once\n", true),
        ("manifest.json", b"{}", false),
    ]);
    let libs = test_fixtures::zip::build(&[
        ("Contents/VC/Tools/MSVC/14.43.34808/lib/x64/msvcrt.lib", b"msvcrt", true),
        ("Contents/VC/Tools/MSVC/14.43.34808/lib/x64/msvcprt.lib", b"msvcprt", true),
        ("Contents/VC/Tools/MSVC/14.43.34808/lib/x64/vcruntime.lib", b"vcruntime", true),
        ("Contents/VC/Tools/MSVC/14.43.34808/lib/x64/oldnames.lib", b"oldnames", true),
        ("Contents/VC/Tools/MSVC/14.43.34808/lib/x64/store/msvcrt.lib", b"store", true),
    ]);
    let vsixes = vec![
        PinnedVsix {
            download: pin(&mut internet, "headers.vsix", headers),
            prefix: "Contents/VC/Tools/MSVC/14.43.34808/include/",
            exclude: &[],
            into: "include",
            label: "test headers",
        },
        PinnedVsix {
            download: pin(&mut internet, "libs.vsix", libs),
            prefix: "Contents/VC/Tools/MSVC/14.43.34808/lib/x64/",
            exclude: &["store/"],
            into: "lib/x64",
            label: "test libraries",
        },
    ];
    let msis = vec![
        sdk_msi(
            &mut internet,
            "headers",
            &[
                ("Include/10.0.26100.0/um", "Windows.h", b"#include <winbase.h>\n"),
                ("Include/10.0.26100.0/um", "WinBase.h", b"#pragma once\n"),
                ("Include/10.0.26100.0/um", "mmsystem.h", b"#pragma once\n"),
                ("Include/10.0.26100.0/shared", "winapifamily.h", b"#pragma once\n"),
                ("Include/10.0.26100.0/shared", "sal.h", b"#pragma once\n"),
                ("Include/10.0.26100.0/winrt", "roapi.h", b"#pragma once\n"),
            ],
        ),
        sdk_msi(
            &mut internet,
            "ucrt",
            &[
                ("Include/10.0.10240.0/ucrt", "stdio.h", b"#include <corecrt.h>\n"),
                ("Include/10.0.10240.0/ucrt", "corecrt.h", b"#pragma once\n"),
                ("Lib/10.0.10240.0/ucrt/x64", "ucrt.lib", b"ucrt"),
                ("Lib/10.0.10240.0/ucrt/x86", "ucrt.lib", b"ucrt x86"),
            ],
        ),
        sdk_msi(
            &mut internet,
            "libs",
            &[
                ("Lib/10.0.26100.0/um/x64", "WinMM.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "kernel32.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "User32.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "Gdi32.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "WinSpool.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "ComDlg32.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "AdvAPI32.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "shell32.lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "Ole32.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "OleAut32.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "Uuid.Lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "odbc32.lib", b"l"),
                ("Lib/10.0.26100.0/um/x64", "odbccp32.lib", b"l"),
            ],
        ),
    ];
    Fixture {
        internet,
        llvm,
        vsixes: Box::leak(vsixes.into_boxed_slice()),
        msis: Box::leak(msis.into_boxed_slice()),
    }
}

fn bootstrap(fixture: &Fixture, root: &Path) -> X64Bootstrap {
    X64Bootstrap::with_byte_source(root, Box::new(fixture.internet.clone())).with_artifacts(
        fixture.llvm,
        fixture.vsixes,
        fixture.msis,
    )
}

#[test]
fn the_bootstrap_lays_out_the_sysroot_and_runs_once() {
    let fixture = fixture();
    let dir = tempfile::tempdir().unwrap();

    let toolchain = bootstrap(&fixture, dir.path())
        .ensure(&ProgressReporter::silent())
        .unwrap_or_else(|error| panic!("{}\n{}", error.message(), error.detail()));

    assert_eq!(toolchain.identity(), identity());
    assert!(toolchain.clang_cl_path().is_file());
    assert!(toolchain.lld_link_path().is_file());
    assert!(!toolchain.llvm_root().join("bin/flang-19").exists());
    let sysroot = dir.path().join("x64/sysroot");
    assert!(sysroot.join("msvc/include/vector").is_file());
    assert!(sysroot.join("msvc/lib/x64/msvcrt.lib").is_file());
    assert!(!sysroot.join("msvc/lib/x64/store").exists());
    assert!(sysroot.join("sdk/Include/10.0.26100/um/Windows.h").is_file());
    assert!(sysroot.join("sdk/Include/10.0.26100/ucrt/stdio.h").is_file());
    assert!(sysroot.join("sdk/Lib/10.0.26100/ucrt/x64/ucrt.lib").is_file());
    assert!(sysroot.join("sdk/Lib/10.0.26100/um/x64/WinMM.Lib").is_file());
    // What the build does not read: another architecture, `winrt`, the unpinned cabinet.
    assert!(!sysroot.join("sdk/Lib/10.0.26100/ucrt/x86").exists());
    assert!(!sysroot.join("sdk/Include/10.0.26100/winrt").exists());
    assert!(!sysroot.join("sdk/Include/10.0.26100/um/skipped.h").exists());
    if case::needed() {
        // `Windows.h` includes `<winbase.h>`; the file is `WinBase.h`.
        assert!(sysroot.join("case/include/winbase.h").exists());
        assert!(sysroot.join("case/lib/winmm.lib").exists());
    }
    assert_eq!(
        toolchain.include_dirs(),
        vec![
            sysroot.join("msvc/include"),
            sysroot.join("sdk/Include/10.0.26100/ucrt"),
            sysroot.join("sdk/Include/10.0.26100/um"),
            sysroot.join("sdk/Include/10.0.26100/shared"),
        ]
    );

    // The Linux linker's stand-in for libxml2 lies where the linker looks first, and comes
    // back if it has gone.
    let stand_in = toolchain.llvm_root().join("lib/libxml2.so.2");
    assert_eq!(stand_in.is_file(), cfg!(target_os = "linux"));
    let _ = fs::remove_file(&stand_in);

    let requests = fixture.internet.requests();
    let again = bootstrap(&fixture, dir.path())
        .ensure(&ProgressReporter::silent())
        .unwrap();
    assert_eq!(again, toolchain);
    assert_eq!(fixture.internet.requests(), requests, "a set-up cache downloads nothing");
    assert_eq!(stand_in.is_file(), cfg!(target_os = "linux"));
}

#[test]
fn an_interrupted_bootstrap_repairs_itself_without_downloading_again() {
    let fixture = fixture();
    let dir = tempfile::tempdir().unwrap();
    bootstrap(&fixture, dir.path())
        .ensure(&ProgressReporter::silent())
        .unwrap();
    // As if killed after the unpack, before the marker.
    fs::remove_file(dir.path().join("x64").join(MARKER)).unwrap();
    fs::remove_file(dir.path().join("x64/sysroot/msvc/include/vector")).unwrap();
    let requests = fixture.internet.requests();

    let toolchain = bootstrap(&fixture, dir.path())
        .ensure(&ProgressReporter::silent())
        .unwrap();

    assert!(dir.path().join("x64/sysroot/msvc/include/vector").is_file());
    assert_eq!(toolchain.identity(), identity());
    assert_eq!(fixture.internet.requests(), requests, "the verified downloads were reused");
}

#[test]
fn a_sysroot_missing_a_library_is_not_marked_complete() {
    let mut fixture = fixture();
    // Drop the `um` libraries.
    let msis: Vec<PinnedMsi> = fixture.msis[..2].to_vec();
    fixture.msis = Box::leak(msis.into_boxed_slice());
    let dir = tempfile::tempdir().unwrap();

    let error = bootstrap(&fixture, dir.path())
        .ensure(&ProgressReporter::silent())
        .unwrap_err();

    assert!(error.message().contains("did not unpack completely"), "{}", error.message());
    assert!(error.detail().contains("kernel32.lib"), "{}", error.detail());
    assert!(X64Cache::inside(dir.path()).installed().is_none());
}

/// The real Microsoft files, unpacked offline from a folder holding them under their pinned
/// names - the sysroot half of the bootstrap without the 1.2 GB compiler.
///
/// ```bash
/// CIV5VP_X64_PAYLOADS=/dir/with/the/fifteen/files \
///   cargo test -p civ5vp-toolchain --lib -- --ignored --nocapture the_real_sysroot
/// ```
#[test]
#[ignore = "needs the pinned Microsoft files in CIV5VP_X64_PAYLOADS"]
fn the_real_sysroot_unpacks_and_checks_complete() {
    let payloads = PathBuf::from(std::env::var_os("CIV5VP_X64_PAYLOADS").unwrap());
    let dir = tempfile::tempdir().unwrap();
    let cache = X64Cache::inside(dir.path());
    fs::create_dir_all(cache.downloads_dir()).unwrap();
    for download in crate::pinned::x64::microsoft_downloads() {
        fs::copy(
            payloads.join(download.file_name),
            cache.downloads_dir().join(download.file_name),
        )
        .unwrap();
    }
    let bootstrap = X64Bootstrap::with_byte_source(dir.path(), Box::new(FakeInternet::default()));
    let started = std::time::Instant::now();
    let extracted = bootstrap
        .microsoft_runtime(&cache.downloads_dir(), &cache.sysroot(), &ProgressReporter::silent())
        .unwrap_or_else(|error| panic!("{}\n{}", error.message(), error.detail()));
    // A stand-in compiler, so the completeness check is about the sysroot.
    let toolchain = cache.toolchain();
    for tool in [toolchain.clang_cl_path(), toolchain.lld_link_path()] {
        fs::create_dir_all(tool.parent().unwrap()).unwrap();
        fs::write(tool, b"").unwrap();
    }
    let builtin = cache.llvm_root().join("lib/clang/19/include");
    fs::create_dir_all(&builtin).unwrap();
    fs::write(builtin.join("stddef.h"), b"").unwrap();
    fs::write(builtin.join("intrin.h"), b"").unwrap();
    let aliases = make_case_aliases(&toolchain).unwrap();
    check_complete(&toolchain).unwrap_or_else(|error| panic!("{}", error.detail()));
    println!("{extracted:?}, {aliases} aliases, in {:?}", started.elapsed());
    if let Some(keep) = std::env::var_os("CIV5VP_X64_KEEP_SYSROOT") {
        let keep = PathBuf::from(keep);
        let _ = fs::remove_dir_all(&keep);
        fs::rename(cache.sysroot(), keep).unwrap();
    }
}
