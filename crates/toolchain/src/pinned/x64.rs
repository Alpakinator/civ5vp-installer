//! What the 64-bit toolchain is allowed to fetch (ADR-0023), transcribed from
//! `docs/pinned-artifacts.md` §9.
//!
//! A second toolchain beside the 32-bit one, not a replacement for it: the 64-bit patch's DLL
//! passes `std::string` and `std::vector` across its boundary with the patch's `server.exe`, so
//! it has to be compiled against the MSVC 14.43 STL and CRT the patch uses, where the 32-bit DLL
//! must use the VC9 runtime the game was built with. The two share nothing but the downloader.
//!
//! The Microsoft half is pinned file by file from Visual Studio's release-channel manifest -
//! `VisualStudio.17.Release/17.14.45+37906.3`, whose package manifest is
//! `da49c304df0fff4e75c20849171840a06840e845ce814104d709dfb5cd461668` - the way `xwin` 0.10
//! reads it. Every URL and SHA-256 here is that manifest's own, and every file was checked
//! against the copy `xwin` downloaded. The sizes are the files', which for the VSIX packages
//! is less than the manifest says (it counts something else; the hash is what matters).

use super::{PinnedDownload, PinnedLlvm};

/// The LLVM release the 64-bit DLL is compiled with: the patch's own, exactly
/// (`64bit/BUILDING.md`, "19.1.7 exactly"). The release's optimisation profile is an LLVM 19
/// one, keyed by how that compiler lays each function out: LLVM 23.1.6, which this was until
/// 2026-11-30, threw it away for 1,411 functions, the hottest of all and the path finder's core
/// among them (ADR-0023).
pub const LLVM_VERSION: &str = "19.1.7";

/// The directory under `lib/clang/` that holds this LLVM's builtin headers.
pub const LLVM_MAJOR: &str = "19";

/// The MSVC toolset whose STL and CRT the DLL is built against - the patch's own
/// (`64bit/BUILDING.md`). The VSIX packages are named for the 14.43.17.13 component; the files
/// inside them are under this, the toolset's real version.
pub const MSVC_VERSION: &str = "14.43.34808";

/// `cl.exe`'s file version for that toolset. clang-cl reads it from `cl.exe` on Windows only and
/// falls back to 19.33 elsewhere, which would change `_MSC_VER`; so it is always passed.
pub const MSVC_COMPATIBILITY_VERSION: &str = "19.43.34808";

/// The Windows SDK, as the include and library folders are named.
pub const SDK_VERSION: &str = "10.0.26100";

/// The pinned LLVM for the host this binary was built for, or `None` on a platform nobody has
/// pinned a build for.
///
/// llvm.org's releases, as `.tar.xz` - 19.1.7 has no `.tar.zst`. GitHub's release API states no
/// SHA-256 for assets this old; both were measured by downloading the asset (2026-11-30), and
/// the Linux one equals the digest in llvm.org's signed attestation. The Linux build needs
/// glibc 2.34, `libstdc++`, `libz` and `libzstd`, and its linker a `libxml2.so.2` the bootstrap
/// stands in for (`x64/xml2_stub.rs`).
pub const fn llvm_for_host() -> Option<PinnedLlvm> {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        Some(PinnedLlvm {
            download: PinnedDownload {
                file_name: "LLVM-19.1.7-Linux-X64.tar.xz",
                url: "https://github.com/llvm/llvm-project/releases/download/llvmorg-19.1.7/LLVM-19.1.7-Linux-X64.tar.xz",
                sha256: "4a5ec53951a584ed36f80240f6fbf8fdd46b4cf6c7ee87cc2d5018dc37caf679",
                approximate_bytes: 1_653_440_720,
            },
            archive_root: "LLVM-19.1.7-Linux-X64",
        })
    }
    #[cfg(all(target_os = "windows", target_arch = "x86_64"))]
    {
        Some(PinnedLlvm {
            download: PinnedDownload {
                file_name: "clang+llvm-19.1.7-x86_64-pc-windows-msvc.tar.xz",
                url: "https://github.com/llvm/llvm-project/releases/download/llvmorg-19.1.7/clang%2Bllvm-19.1.7-x86_64-pc-windows-msvc.tar.xz",
                sha256: "b4557b4f012161f56a2f5d9e877ab9635cafd7a08f7affe14829bd60c9d357f0",
                approximate_bytes: 845_236_708,
            },
            archive_root: "clang+llvm-19.1.7-x86_64-pc-windows-msvc",
        })
    }
    #[cfg(not(any(
        all(target_os = "linux", target_arch = "x86_64"),
        all(target_os = "windows", target_arch = "x86_64")
    )))]
    {
        None
    }
}

/// One VSIX package: a zip, of which one folder is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedVsix {
    pub download: PinnedDownload,
    /// The folder inside the zip that is kept, with its trailing `/`.
    pub prefix: &'static str,
    /// Folders under [`Self::prefix`] that are left out, with their trailing `/`.
    pub exclude: &'static [&'static str],
    /// Where it goes, relative to the MSVC root of the sysroot.
    pub into: &'static str,
    /// What it is, for a sentence a player reads.
    pub label: &'static str,
}

/// The MSVC STL and CRT: the headers, and the x64 import libraries `/MD` links against.
///
/// The import libraries - `msvcrt.lib`, `msvcprt.lib`, `vcruntime.lib`, `oldnames.lib` - are in
/// the `x64.Store.base` package's `lib/x64`, not in `x64.Desktop.base`, which holds only the
/// static runtime (`libcmt.lib`, `libcpmt.lib`) a `/MD` DLL does not link; `xwin` takes them from
/// there too. The Store package's own `store` and `uwp` libraries beside them are left out.
pub const VSIXES: &[PinnedVsix] = &[
    PinnedVsix {
        download: PinnedDownload {
            file_name: "Microsoft.VC.14.43.17.13.CRT.Headers.base.vsix",
            url: "https://download.visualstudio.microsoft.com/download/pr/a83e9581-0ba5-47ea-8868-dcbf39b074c5/7024677a750afaffd782ac02019b4411e3dcbada380ed2b9f1af011788c024d8/Microsoft.VC.14.43.17.13.CRT.Headers.base.vsix",
            sha256: "7024677a750afaffd782ac02019b4411e3dcbada380ed2b9f1af011788c024d8",
            approximate_bytes: 2_107_050,
        },
        prefix: "Contents/VC/Tools/MSVC/14.43.34808/include/",
        exclude: &[],
        into: "include",
        label: "C++ runtime headers",
    },
    PinnedVsix {
        download: PinnedDownload {
            file_name: "Microsoft.VC.14.43.17.13.CRT.x64.Store.base.vsix",
            url: "https://download.visualstudio.microsoft.com/download/pr/a83e9581-0ba5-47ea-8868-dcbf39b074c5/7085573f096438cf8347231be4684231fb8942cf3fee24e1dda810d8463c0c79/Microsoft.VC.14.43.17.13.CRT.x64.Store.base.vsix",
            sha256: "7085573f096438cf8347231be4684231fb8942cf3fee24e1dda810d8463c0c79",
            approximate_bytes: 27_336_523,
        },
        prefix: "Contents/VC/Tools/MSVC/14.43.34808/lib/x64/",
        exclude: &["store/", "uwp/"],
        into: "lib/x64",
        label: "C++ runtime libraries",
    },
];

/// One Windows SDK MSI, with only the cabinets that hold files the build reads.
///
/// An MSI's cabinets are listed in its `Media` table and its files are routed to them by
/// sequence number; the files in the cabinets not listed here are skipped, because nothing the
/// DLL or the stubs include or link is in them. Which ones those are was measured, not guessed:
/// every system header the C++14 and C++23 compiles of all 179 sources and the stubs open
/// (`/showIncludes`), and every library the link resolves symbols from (its map file), against
/// the whole SDK `xwin` lays out (2026-11-29). `winrt` and `cppwinrt`, which the patch's
/// Windows build has on its include path because `vcvars64` puts them there, are never opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PinnedMsi {
    pub msi: PinnedDownload,
    pub cabs: &'static [PinnedDownload],
    pub label: &'static str,
}

/// The Windows SDK 10.0.26100 files and the Universal CRT.
///
/// The UCRT comes from the manifest's own `Microsoft.Windows.UniversalCRT.HeadersLibsSources.Msi`
/// package (10.0.26624.1), as `xwin` takes it, and lands beside the SDK's headers under
/// `10.0.26100`: that is the layout the DLL that played identical games was built against.
pub const SDK_MSIS: &[PinnedMsi] = &[
    PinnedMsi {
        msi: sdk_installer(
            "Windows SDK Desktop Headers x86-x86_en-us.msi",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/Windows%20SDK%20Desktop%20Headers%20x86-x86_en-us.msi",
            "a5eb35e4e836294000a72d92d18bb974de35441b1ba6ef6ff3e6a35fb39c702f",
            790_528,
        ),
        cabs: &[sdk_installer(
            "2e876dd22fa5e6785f137e3422dd50ec.cab",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/2e876dd22fa5e6785f137e3422dd50ec.cab",
            "e1b42d05fb550f843ef12767dacea7e4c1056de690202cf645d28b5b1ffdb352",
            9_232_917,
        )],
        label: "Windows desktop headers",
    },
    PinnedMsi {
        msi: sdk_installer(
            "Windows SDK for Windows Store Apps Headers-x86_en-us.msi",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/Windows%20SDK%20for%20Windows%20Store%20Apps%20Headers-x86_en-us.msi",
            "f03974f3b8ab3539b7242a8b97b2b75faf777685eb507c0bf26b5e45638e65e1",
            1_064_960,
        ),
        cabs: &[sdk_installer(
            "8125ee239710f33ea485965f76fae646.cab",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/8125ee239710f33ea485965f76fae646.cab",
            "651a4af712b84feb5ed1e6d49e2e5e7ab24cc4e1395922840a950c21a90dcd7b",
            5_798_683,
        )],
        label: "Windows API headers",
    },
    PinnedMsi {
        msi: sdk_installer(
            "Windows SDK for Windows Store Apps Headers OnecoreUap-x86_en-us.msi",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/Windows%20SDK%20for%20Windows%20Store%20Apps%20Headers%20OnecoreUap-x86_en-us.msi",
            "000706c5007e2427b9b1b6ced1fa21851e17ee53434bdb9897aa46565d172eed",
            471_040,
        ),
        cabs: &[sdk_installer(
            "e89e3dcbb016928c7e426238337d69eb.cab",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/e89e3dcbb016928c7e426238337d69eb.cab",
            "7981480b62cab7b75f8827cc92e4a53ecb39fe2abbde30fd76ac24a7f80c4bb6",
            922_291,
        )],
        label: "Windows shared headers",
    },
    PinnedMsi {
        msi: sdk_installer(
            "Windows SDK Desktop Libs x64-x86_en-us.msi",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/Windows%20SDK%20Desktop%20Libs%20x64-x86_en-us.msi",
            "07b8711bd09a5d393b44acd893c5a4fb22fb5b209b537fe955d9e4eaa78e1cb5",
            528_384,
        ),
        cabs: &[sdk_installer(
            "58314d0646d7e1a25e97c902166c3155.cab",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/58314d0646d7e1a25e97c902166c3155.cab",
            "5af04452d9edf7222379c4e4c921c8fb5b44432768ee6250160b817efe151a79",
            16_641_906,
        )],
        label: "Windows desktop libraries",
    },
    PinnedMsi {
        msi: sdk_installer(
            "Windows SDK for Windows Store Apps Libs-x86_en-us.msi",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/Windows%20SDK%20for%20Windows%20Store%20Apps%20Libs-x86_en-us.msi",
            "6e178ba010e8217ec34bedd636190e2b1eacc17c49029989a447b1a1cbc7ac72",
            528_384,
        ),
        // `kernel32`, `user32`, `ole32`, `oleaut32`, `uuid`, `winmm` and `advapi32` for x64 live
        // here, not in the desktop libraries.
        cabs: &[sdk_installer(
            "f9b24c8280986c0683fbceca5326d806.cab",
            "https://download.visualstudio.microsoft.com/download/pr/8d9439fc-b60d-44e9-88b6-bae33b111f88/Win11Sdk/Sept2026Servicing26100/WindowsSDK261009457/Installers/f9b24c8280986c0683fbceca5326d806.cab",
            "e5254718441412b551fc53efb164dce9e8d0ed9eed356e22d02482d6bb786513",
            7_284_850,
        )],
        label: "Windows API libraries",
    },
    PinnedMsi {
        msi: sdk_installer(
            "Universal CRT Headers Libraries and Sources-x86_en-us.msi",
            "https://download.visualstudio.microsoft.com/download/pr/fb762014-2a36-4840-8a24-7ff61d1ee019/975874342d151b32b3f4e0eac90db7c8/universal%20crt%20headers%20libraries%20and%20sources-x86_en-us.msi",
            "54448641eef058318b540188245a62982f97ccc462c0c1c1cf3c6d771e26f214",
            405_504,
        ),
        cabs: &[
            // The headers.
            sdk_installer(
                "b2f03f34ff83ec013b9e45c7cd8e8a73.cab",
                "https://download.visualstudio.microsoft.com/download/pr/4a925113-4714-47d1-8e22-1d149bb57d9f/6d97f0ae0c61820e66c6ac988de5f096/b2f03f34ff83ec013b9e45c7cd8e8a73.cab",
                "d0edd2447f7314f283f61b3db56eb65e01ca2b6f24bd4be52aaa285466fbc1ff",
                140_191,
            ),
            // The x64 libraries. Most of its 36 MB is the static `libucrt.lib`, which `/MD` does
            // not use - but a cabinet comes whole.
            sdk_installer(
                "a1e2a83aa8a71c48c742eeaff6e71928.cab",
                "https://download.visualstudio.microsoft.com/download/pr/7d9e4bde-cfb6-4a65-9cf1-8c013670a545/c1b2fdd6a1d50f343b8ed11484250233/a1e2a83aa8a71c48c742eeaff6e71928.cab",
                "c777aea86b4126c90b7ae9017a2bf753f57b9dd450761db7d312d5bd8f5874fa",
                36_296_724,
            ),
        ],
        label: "Universal C runtime",
    },
];

const fn sdk_installer(
    file_name: &'static str,
    url: &'static str,
    sha256: &'static str,
    bytes: u64,
) -> PinnedDownload {
    PinnedDownload {
        file_name,
        url,
        sha256,
        approximate_bytes: bytes,
    }
}

/// Every Microsoft file the 64-bit toolchain downloads.
pub fn microsoft_downloads() -> impl Iterator<Item = &'static PinnedDownload> {
    VSIXES.iter().map(|vsix| &vsix.download).chain(
        SDK_MSIS
            .iter()
            .flat_map(|msi| std::iter::once(&msi.msi).chain(msi.cabs.iter())),
    )
}

/// Everything a first 64-bit bootstrap downloads on this host, in bytes - what the up-front
/// sentence is computed from, so the figure cannot go stale.
pub fn approximate_download_total() -> u64 {
    microsoft_downloads()
        .map(|download| download.approximate_bytes)
        .sum::<u64>()
        + llvm_for_host().map_or(0, |llvm| llvm.download.approximate_bytes)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn is_hash(text: &str) -> bool {
        text.len() == 64 && text.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
    }

    /// A pinned artifact with no checksum is not pinned, and two pins sharing a file name would
    /// overwrite each other in the downloads folder.
    #[test]
    fn every_microsoft_file_is_pinned_by_hash_under_a_name_of_its_own() {
        let mut names = BTreeSet::new();
        for download in microsoft_downloads() {
            assert!(is_hash(download.sha256), "{}", download.file_name);
            assert!(
                download
                    .url
                    .starts_with("https://download.visualstudio.microsoft.com/"),
                "{}",
                download.url
            );
            assert!(download.approximate_bytes > 0);
            assert!(names.insert(download.file_name), "{}", download.file_name);
            assert!(!download.file_name.contains(['/', '\\']));
        }
        assert_eq!(names.len(), 15);
    }

    /// The VSIX URLs carry their own hash in the path; a pin whose two hashes disagree was
    /// copied from two different packages.
    #[test]
    fn a_vsix_url_names_the_hash_it_is_pinned_by() {
        for vsix in VSIXES {
            assert!(vsix.download.url.contains(vsix.download.sha256));
            assert!(vsix.download.url.ends_with(vsix.download.file_name));
            assert!(vsix.prefix.contains(MSVC_VERSION));
            assert!(vsix.prefix.ends_with('/'));
        }
    }

    #[test]
    fn every_cabinet_is_named_by_its_url() {
        for msi in SDK_MSIS {
            assert!(!msi.cabs.is_empty(), "{}", msi.msi.file_name);
            for cab in msi.cabs {
                assert!(cab.file_name.ends_with(".cab"));
                assert!(cab.url.ends_with(cab.file_name), "{}", cab.url);
            }
        }
    }

    #[test]
    fn the_host_llvm_is_the_pinned_version() {
        let Some(llvm) = llvm_for_host() else {
            return;
        };
        assert!(is_hash(llvm.download.sha256));
        assert!(llvm.download.url.contains(LLVM_VERSION));
        assert!(llvm.download.file_name.ends_with(".tar.xz"));
        assert!(llvm.archive_root.contains(LLVM_VERSION));
        assert!(LLVM_VERSION.starts_with(LLVM_MAJOR));
    }

    /// ADR-0023's figures: 1.76 GB on Linux, 0.95 GB on Windows (1.6 and 0.8 as the installer's
    /// sentences count a gigabyte). The Microsoft share is
    /// about 110 MB either way.
    #[test]
    fn the_download_total_is_the_documented_size() {
        let microsoft: u64 = microsoft_downloads().map(|d| d.approximate_bytes).sum();
        assert!((105_000_000..115_000_000).contains(&microsoft), "{microsoft}");
        let total = approximate_download_total();
        if cfg!(target_os = "linux") {
            assert!((1_755_000_000..1_775_000_000).contains(&total), "{total}");
        }
        if cfg!(windows) {
            assert!((945_000_000..965_000_000).contains(&total), "{total}");
        }
    }
}
