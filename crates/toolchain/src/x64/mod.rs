//! The 64-bit toolchain: LLVM 19.1.7, the patch's own compiler, and Microsoft's current C++
//! runtime and Windows SDK, for the
//! 64-bit patch's game DLL (ADR-0023).
//!
//! A second Toolchain Cache inside the first one's folder, with its own downloads, its own
//! completeness marker and its own identity, and nothing shared with the 32-bit toolchain but
//! the downloader and the MSI/CAB readers. Its bootstrap follows the 32-bit one's shape:
//!
//! 1. A complete cache is used as it is.
//! 2. Whatever an interrupted run left is thrown away; verified downloads are kept.
//! 3. LLVM's `.tar.xz` and the fifteen Microsoft files are fetched - side by side, since they
//!    come from different servers - resumed and hash-checked like every pinned download.
//! 4. LLVM is unpacked to the few files the build runs ([`is_kept`]); the two VSIX packages
//!    and six MSIs to a sysroot laid out the way the build names it:
//!
//!    ```text
//!    sysroot/msvc/include                         the STL and CRT headers
//!    sysroot/msvc/lib/x64                         msvcrt.lib, msvcprt.lib, vcruntime.lib, ...
//!    sysroot/sdk/Include/10.0.26100/{ucrt,um,shared}
//!    sysroot/sdk/Lib/10.0.26100/{ucrt,um}/x64
//!    sysroot/case/{include,lib}                   Linux only: the case aliases (see `case`)
//!    ```
//! 5. On a case-sensitive file system, the headers' own `#include`s and the libraries' names
//!    get their case aliases.
//! 6. The files the build cannot do without are checked for, and only then is the marker
//!    written.

pub(crate) mod case;
mod sdk;
mod vsix;
mod xml2_stub;

use std::fs;
use std::path::{Path, PathBuf};

use civ5vp_core::{ProgressReporter, Stage};

use crate::download::{ByteSource, HttpByteSource, fetch};
use crate::error::{ToolchainError, io_error};
use crate::pinned::PinnedLlvm;
use crate::pinned::x64::{
    LLVM_MAJOR, LLVM_VERSION, MSVC_VERSION, PinnedMsi, PinnedVsix, SDK_MSIS, SDK_VERSION, VSIXES,
    llvm_for_host,
};

/// The marker, as the 32-bit cache names its own.
const MARKER: &str = ".toolchain-complete";

/// The version of this module's layout. Bumping it invalidates every existing 64-bit cache.
const LAYOUT_VERSION: u32 = 1;

/// The tools in LLVM's `bin/` the 64-bit build runs, under every name they are reached by.
///
/// On Linux `clang-cl` → `clang` → `clang-19` and `lld-link` → `lld` are symlinks inside the
/// archive; on Windows each is a copy. `lld-link /lib` is the librarian too, so `llvm-lib` is
/// not needed, nor is the rest of a `bin/` of several gigabytes.
const KEPT_TOOLS: &[&str] = &[
    "clang",
    "clang-19",
    "clang-cl",
    "lld",
    "lld-link",
    "clang-cl.exe",
    "lld-link.exe",
];

/// Whether one member of the LLVM archive belongs in the 64-bit cache: a tool from
/// [`KEPT_TOOLS`], or one of clang's builtin headers. Nothing else is read - the Linux release
/// links its tools statically against LLVM, and the Windows target needs none of clang's
/// runtime libraries.
fn is_kept(relative: &str) -> bool {
    if let Some(rest) = relative.strip_prefix("lib/clang/") {
        return rest
            .strip_prefix(LLVM_MAJOR)
            .and_then(|rest| rest.strip_prefix("/include/"))
            .is_some_and(|file| !file.is_empty());
    }
    relative
        .strip_prefix("bin/")
        .is_some_and(|tool| KEPT_TOOLS.contains(&tool))
}

/// The libraries the DLL's link line names (`build64::flags::DEFAULT_LIBS`), plus the runtime
/// `/MD` pulls in by directive. A sysroot missing one would fail minutes into a build.
const REQUIRED_LIBRARIES: &[&str] = &[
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
    "msvcrt.lib",
    "msvcprt.lib",
    "vcruntime.lib",
    "oldnames.lib",
    "ucrt.lib",
];

/// Headers whose absence means a part of the sysroot did not land: one per include folder.
const REQUIRED_HEADERS: &[&str] = &[
    "vector",
    "yvals_core.h",
    "stdio.h",
    "corecrt.h",
    "Windows.h",
    "mmsystem.h",
    "winapifamily.h",
    "sal.h",
];

/// A complete 64-bit toolchain in the cache.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct X64Toolchain {
    identity: String,
    llvm_root: PathBuf,
    sysroot: PathBuf,
}

impl X64Toolchain {
    /// `llvm-19.1.7+msvc-14.43.34808+sdk-10.0.26100` - folded into the 64-bit DLL's Build
    /// Fingerprint.
    pub fn identity(&self) -> &str {
        &self.identity
    }

    /// Root of the unpacked LLVM: `bin/clang-cl`, `bin/lld-link`, `lib/clang/19/include`.
    pub fn llvm_root(&self) -> &Path {
        &self.llvm_root
    }

    pub fn clang_cl_path(&self) -> PathBuf {
        crate::tarball::clang_path(&self.llvm_root)
    }

    pub fn lld_link_path(&self) -> PathBuf {
        crate::tarball::lld_link_path(&self.llvm_root)
    }

    /// The system include folders in `vcvars64`'s order: the STL and CRT, then the SDK's
    /// `ucrt`, `um` and `shared`. Not the case aliases - see [`Self::case_include_dir`].
    pub fn include_dirs(&self) -> Vec<PathBuf> {
        let sdk = self.sysroot.join("sdk").join("Include").join(SDK_VERSION);
        std::iter::once(self.sysroot.join("msvc").join("include"))
            .chain(sdk::INCLUDE_KINDS.iter().map(|kind| sdk.join(kind)))
            .collect()
    }

    /// The case aliases the toolchain's own headers need; empty on Windows.
    pub fn case_include_dir(&self) -> PathBuf {
        self.sysroot.join("case").join("include")
    }

    /// The library folders, in `vcvars64`'s `LIB` order, with the case aliases last where a
    /// file system needs them.
    pub fn lib_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = real_lib_dirs(&self.sysroot);
        if case::needed() {
            dirs.push(self.sysroot.join("case").join("lib"));
        }
        dirs
    }
}

fn real_lib_dirs(sysroot: &Path) -> Vec<PathBuf> {
    let sdk = sysroot.join("sdk").join("Lib").join(SDK_VERSION);
    std::iter::once(sysroot.join("msvc").join("lib").join("x64"))
        .chain(sdk::LIB_KINDS.iter().map(|kind| sdk.join(kind).join("x64")))
        .collect()
}

/// The identity of the 64-bit toolchain the pins describe.
pub fn identity() -> String {
    format!("llvm-{LLVM_VERSION}+msvc-{MSVC_VERSION}+sdk-{SDK_VERSION}")
}

/// The 64-bit cache's folder inside the Toolchain Cache.
///
/// ```text
/// <root>/downloads/            verified downloads: the LLVM archive, 2 VSIX, 6 MSI, 7 CAB
/// <root>/llvm-19.1.7/          the compiler and linker
/// <root>/sysroot/              the MSVC runtime and the Windows SDK, laid out as above
/// <root>/.toolchain-complete   written last: the identity and the layout version
/// ```
#[derive(Debug, Clone)]
pub struct X64Cache {
    root: PathBuf,
}

impl X64Cache {
    /// `toolchain_cache_root` is the 32-bit Toolchain Cache's own root; this lives in its `x64`
    /// folder, so clearing the Toolchain Cache clears both.
    pub fn inside(toolchain_cache_root: &Path) -> Self {
        Self {
            root: toolchain_cache_root.join("x64"),
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.root.join("downloads")
    }

    pub fn llvm_root(&self) -> PathBuf {
        self.root.join(format!("llvm-{LLVM_VERSION}"))
    }

    pub fn sysroot(&self) -> PathBuf {
        self.root.join("sysroot")
    }

    fn marker_contents() -> String {
        format!("{} layout-{LAYOUT_VERSION}", identity())
    }

    /// The toolchain in this cache, if a complete one with this identity is there.
    pub fn installed(&self) -> Option<X64Toolchain> {
        let recorded = fs::read_to_string(self.root.join(MARKER)).ok()?;
        if recorded.trim() != Self::marker_contents() {
            return None;
        }
        if !self.llvm_root().is_dir() || !self.sysroot().is_dir() {
            return None;
        }
        Some(self.toolchain())
    }

    fn toolchain(&self) -> X64Toolchain {
        X64Toolchain {
            identity: identity(),
            llvm_root: self.llvm_root(),
            sysroot: self.sysroot(),
        }
    }

    /// Everything but the verified downloads goes.
    pub fn discard_partial_state(&self) -> Result<(), ToolchainError> {
        let marker = self.root.join(MARKER);
        if marker.exists() {
            fs::remove_file(&marker)
                .map_err(|error| io_error("clear the toolchain marker", &marker, &error))?;
        }
        for directory in [self.llvm_root(), self.sysroot()] {
            if directory.exists() {
                fs::remove_dir_all(&directory).map_err(|error| {
                    io_error("clear a partly-installed toolchain", &directory, &error)
                })?;
            }
        }
        Ok(())
    }

    pub fn mark_complete(&self) -> Result<X64Toolchain, ToolchainError> {
        let marker = self.root.join(MARKER);
        let temporary = self.root.join(format!("{MARKER}.new"));
        fs::write(&temporary, Self::marker_contents())
            .map_err(|error| io_error("write the toolchain marker", &temporary, &error))?;
        fs::rename(&temporary, &marker)
            .map_err(|error| io_error("write the toolchain marker", &marker, &error))?;
        Ok(self.toolchain())
    }
}

/// The sentence to show before a first 64-bit compile, while it still costs a download -
/// `None` once the 64-bit toolchain is set up.
pub fn first_run_expectation(cache: &X64Cache) -> Option<String> {
    if cache.installed().is_some() {
        return None;
    }
    let gigabytes =
        crate::pinned::x64::approximate_download_total() as f64 / (1024.0 * 1024.0 * 1024.0);
    Some(format!(
        "The first 64-bit DLL compile downloads about {gigabytes:.1} GB of build tools, once. The \
         compile itself then takes about 10 minutes."
    ))
}

/// Acquires the 64-bit toolchain into an [`X64Cache`].
pub struct X64Bootstrap {
    cache: X64Cache,
    source: Box<dyn ByteSource + Send + Sync>,
    llvm: Option<PinnedLlvm>,
    vsixes: &'static [PinnedVsix],
    msis: &'static [PinnedMsi],
}

impl X64Bootstrap {
    /// The real bootstrap, over HTTPS, into `<toolchain_cache_root>/x64`.
    pub fn new(toolchain_cache_root: &Path) -> Self {
        Self::with_byte_source(toolchain_cache_root, Box::new(HttpByteSource::new()))
    }

    /// The same with the network replaced.
    pub fn with_byte_source(
        toolchain_cache_root: &Path,
        source: Box<dyn ByteSource + Send + Sync>,
    ) -> Self {
        Self {
            cache: X64Cache::inside(toolchain_cache_root),
            source,
            llvm: llvm_for_host(),
            vsixes: VSIXES,
            msis: SDK_MSIS,
        }
    }

    /// Different artifacts. Test-only: in production the answer is `docs/pinned-artifacts.md`.
    #[cfg(test)]
    fn with_artifacts(
        mut self,
        llvm: PinnedLlvm,
        vsixes: &'static [PinnedVsix],
        msis: &'static [PinnedMsi],
    ) -> Self {
        self.llvm = Some(llvm);
        self.vsixes = vsixes;
        self.msis = msis;
        self
    }

    pub fn cache(&self) -> &X64Cache {
        &self.cache
    }

    /// The 64-bit toolchain, bootstrapping it first if the cache does not hold one.
    pub fn ensure(&self, progress: &ProgressReporter) -> Result<X64Toolchain, ToolchainError> {
        if let Some(toolchain) = self.cache.installed() {
            self.stand_in_for_libxml2()?;
            progress.report(
                Stage::Build,
                format!(
                    "The 64-bit build tools are already set up ({}).",
                    toolchain.identity()
                ),
            );
            return Ok(toolchain);
        }
        let Some(llvm) = self.llvm else {
            return Err(ToolchainError::new(
                "The installer has no compiler for this kind of computer, so it cannot build the \
                 64-bit DLL here.",
                format!(
                    "no pinned LLVM {LLVM_VERSION} for {}-{}",
                    std::env::consts::OS,
                    std::env::consts::ARCH
                ),
            ));
        };

        let total = llvm.download.approximate_bytes + self.microsoft_bytes();
        progress.report(
            Stage::Build,
            format!(
                "Setting up the 64-bit build tools. This happens once and downloads about \
                 {:.1} GB.",
                total as f64 / (1024.0 * 1024.0 * 1024.0)
            ),
        );
        fs::create_dir_all(self.cache.root())
            .map_err(|error| io_error("create the toolchain folder", self.cache.root(), &error))?;
        self.cache.discard_partial_state()?;

        let started = std::time::Instant::now();
        let downloads = self.cache.downloads_dir();
        let sysroot = self.cache.sysroot();
        // LLVM comes from GitHub, the rest from Microsoft: side by side, the small Microsoft
        // files download and unpack while the compiler is still arriving. A failure on one
        // side leaves the other's verified downloads in place for the retry.
        let (compiler, microsoft) = std::thread::scope(|scope| {
            let compiler = scope.spawn(|| {
                let archive = fetch(self.source.as_ref(), &llvm.download, &downloads, progress)?;
                progress.report(Stage::Build, "Unpacking the 64-bit compiler.");
                crate::tarball::extract_llvm_keeping(
                    &archive,
                    llvm.archive_root,
                    &self.cache.llvm_root(),
                    &is_kept,
                    progress,
                )
            });
            let microsoft = self.microsoft_runtime(&downloads, &sysroot, progress);
            (compiler.join(), microsoft)
        });
        let microsoft = microsoft?;
        compiler.map_err(|_| {
            ToolchainError::new(
                "The 64-bit compiler could not be set up. Try again.",
                "the compiler download and unpack thread panicked",
            )
        })??;

        self.stand_in_for_libxml2()?;

        let toolchain = self.cache.toolchain();
        let aliases = make_case_aliases(&toolchain)?;
        check_complete(&toolchain)?;

        progress.report(
            Stage::Build,
            format!(
                "The 64-bit build tools are ready: {} runtime and SDK files ({} MB) and {aliases} \
                 case aliases. It took {}.",
                microsoft.files,
                microsoft.bytes / (1024 * 1024),
                crate::download::human_duration(started.elapsed())
            ),
        );
        self.cache.mark_complete()
    }

    /// llvm.org's Linux linker will not start without a `libxml2.so.2`, which it never calls
    /// here and newer distributions no longer have: the installer's own stand-in goes beside
    /// the tools ([`xml2_stub`]), and is put back if it has gone.
    fn stand_in_for_libxml2(&self) -> Result<(), ToolchainError> {
        let llvm_root = self.cache.llvm_root();
        if cfg!(target_os = "linux") && !xml2_stub::path(&llvm_root).is_file() {
            xml2_stub::write(&llvm_root)?;
        }
        Ok(())
    }

    fn microsoft_bytes(&self) -> u64 {
        self.vsixes
            .iter()
            .map(|vsix| vsix.download.approximate_bytes)
            .chain(self.msis.iter().flat_map(|msi| {
                std::iter::once(msi.msi.approximate_bytes)
                    .chain(msi.cabs.iter().map(|cab| cab.approximate_bytes))
            }))
            .sum()
    }

    /// Fetch and unpack the two VSIX packages and the six MSIs into the sysroot.
    fn microsoft_runtime(
        &self,
        downloads: &Path,
        sysroot: &Path,
        progress: &ProgressReporter,
    ) -> Result<vsix::Extracted, ToolchainError> {
        let mut total = vsix::Extracted::default();
        for package in self.vsixes {
            let path = fetch(self.source.as_ref(), &package.download, downloads, progress)?;
            progress.report(Stage::Build, format!("Unpacking the {}.", package.label));
            let archive = vsix::Archive::open(&path)?;
            let extracted = vsix::extract_prefix(
                &archive,
                package.prefix,
                package.exclude,
                &sysroot.join("msvc").join(package.into),
            )?;
            total.files += extracted.files;
            total.bytes += extracted.bytes;
        }
        for msi in self.msis {
            for download in std::iter::once(&msi.msi).chain(msi.cabs.iter()) {
                fetch(self.source.as_ref(), download, downloads, progress)?;
            }
            let extracted = sdk::extract(msi, downloads, &sysroot.join("sdk"), progress)?;
            total.files += extracted.files;
            total.bytes += extracted.bytes;
        }
        Ok(total)
    }
}

/// The headers' and libraries' own case aliases, on a file system that needs them. Returns how
/// many were made.
fn make_case_aliases(toolchain: &X64Toolchain) -> Result<usize, ToolchainError> {
    if !case::needed() {
        return Ok(0);
    }
    let include_dirs = toolchain.include_dirs();
    let names = case::included_names(&include_dirs)?;
    let index = case::CaseIndex::build(&include_dirs)?;
    let headers = case::alias_includes(
        &names,
        &include_dirs,
        &index,
        &toolchain.case_include_dir(),
    )?;
    let libraries = case::alias_libraries(
        &real_lib_dirs(&toolchain.sysroot),
        &toolchain.sysroot.join("case").join("lib"),
    )?;
    Ok(headers.len() + libraries)
}

/// The files no build gets far without, checked before the marker says the toolchain is
/// complete - looked up the way the compiler and linker will look, with the aliases.
fn check_complete(toolchain: &X64Toolchain) -> Result<(), ToolchainError> {
    let mut missing = Vec::new();
    for tool in [toolchain.clang_cl_path(), toolchain.lld_link_path()] {
        if !tool.exists() {
            missing.push(tool.display().to_string());
        }
    }
    let builtin = toolchain
        .llvm_root
        .join("lib")
        .join("clang")
        .join(LLVM_MAJOR)
        .join("include");
    for header in ["stddef.h", "intrin.h"] {
        if !builtin.join(header).is_file() {
            missing.push(format!("clang's {header}"));
        }
    }
    let mut include_search = toolchain.include_dirs();
    include_search.push(toolchain.case_include_dir());
    for header in REQUIRED_HEADERS {
        if !resolves(&include_search, header) {
            missing.push((*header).to_owned());
        }
    }
    let lib_dirs = toolchain.lib_dirs();
    for library in REQUIRED_LIBRARIES {
        if !resolves(&lib_dirs, library) {
            missing.push((*library).to_owned());
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    Err(ToolchainError::new(
        "The 64-bit build tools did not unpack completely. Press 'Clear stored data' under 'More \
         options', 'Storage', then try again.",
        format!("missing after unpacking: {}", missing.join(", ")),
    ))
}

/// Whether `name` resolves in one of `dirs` - case-insensitively where the file system is.
fn resolves(dirs: &[PathBuf], name: &str) -> bool {
    dirs.iter().any(|dir| {
        if dir.join(name).exists() {
            return true;
        }
        !case::needed()
            && fs::read_dir(dir).is_ok_and(|entries| {
                entries
                    .flatten()
                    .any(|entry| entry.file_name().to_string_lossy().eq_ignore_ascii_case(name))
            })
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
