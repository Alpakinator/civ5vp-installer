//! Building the 64-bit patch's game DLL with the 64-bit toolchain (ADR-0023).
//!
//! The patch's own recipe - `64bit/tools/x64-dll/build.py --config release` with its
//! `closedlib-stubs/build_stubs.py` - in process, in this order:
//!
//! 1. **The source.** Its lock's fingerprint is checked, its 43-civ setting resolved, its
//!    version string made (`<describe> Copy`, `+m43` for the 43-civ DLL) - [`source`].
//! 2. **Case aliases** for what the sources include in another case than the SDK spells it
//!    (`<MMSystem.h>`), on a case-sensitive file system only - `x64::case`.
//! 3. **Import libraries** for the three runtime DLLs the release ships, from their export
//!    tables ([`pe`]), by `lld-link /lib /def:`.
//! 4. **The stubs** of the closed libraries, compiled and archived one library per group, each
//!    with its generated `__imp_` pointer file ([`coff`]).
//! 5. **The DLL**: the precompiled header, then every source in parallel, all as LTO bitcode;
//!    `commit_id.inc` comes from a VFS overlay so the source folder is never written.
//! 6. **One full-LTO link**, single-threaded, with the patch's own repeatability settings.
//! 7. **The check** ([`verify`]) the patch's server would otherwise make at load time: a
//!    PE32+ AMD64 DLL, the release's exports exactly, and no database import the release's DLL
//!    does not have. Only then is it copied to where the Core asked for it.
//!
//! Every build starts from an empty build folder: no incremental rebuilds. The compile is two
//! minutes on four threads; the link, which dominates, cannot be reused anyway.
//!
//! # `SOURCE_DATE_EPOCH`
//!
//! `__DATE__` and `__TIME__` come from [`SOURCE_DATE_EPOCH`], a constant: the patch's build
//! takes the time of its tools commit, which a plain source copy does not have, and the time of
//! the build would make two builds of one source two different DLLs. The constant is the
//! 0.1b5h2 release's own value - its DLL reads `Nov 29 2026` `00:22:45` - so for that release the
//! dates match the DLL this one replaces; for later releases it is merely fixed.

pub(crate) mod coff;
pub(crate) mod flags;
pub(crate) mod pe;
pub(crate) mod source;
mod verify;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use civ5vp_core::{Patch64BuildRequest, ProgressReporter, Stage};

use crate::build::{BuildLog, ToolCommand, ToolInvoker, ToolOutput, excerpt};
use crate::error::{ToolchainError, io_error};
use crate::x64::{X64Toolchain, case};

/// See the module documentation.
pub const SOURCE_DATE_EPOCH: &str = "1795911765";

/// The release's own DLL inside the runtime folder.
pub const RELEASE_DLL: &str = "CvGameCore_Expansion2_x64.dll";

/// The build folder's name, beside the requested output.
const BUILD_DIR: &str = "patch64-build";

/// What the patch's build takes out of its compiler's environment (`nice_env`): the variables
/// through which a Visual Studio prompt would add its own headers, libraries or flags.
const COMPILER_ENV_REMOVED: &[&str] = &["INCLUDE", "LIB", "LIBPATH", "CL", "_CL_", "LINK", "_LINK_"];

/// What its linker runs without; `LIB` is then set to the sysroot's folders.
const LINKER_ENV_REMOVED: &[&str] = &[
    "INCLUDE",
    "LIBPATH",
    "CL",
    "_CL_",
    "LINK",
    "_LINK_",
    "SOURCE_DATE_EPOCH",
];

/// One 64-bit DLL build.
pub struct Patch64Build<'a> {
    toolchain: &'a X64Toolchain,
    invoker: &'a dyn ToolInvoker,
    parallelism: usize,
}

/// How well a release's profile fitted the compile, counted from the compiler's own warnings as
/// the patch's `build.py` counts them (`PGO_DIAG_PATTERNS`). A function the profile does not fit
/// is compiled as without a profile: slower, never wrong.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProfileFit {
    /// Functions whose flow differs from the one the profile was trained on.
    pub mismatched: usize,
    /// Functions the profile does not know.
    pub missing: usize,
}

impl ProfileFit {
    pub(crate) fn of(outputs: &[String]) -> Self {
        let count = |needle: &str| {
            outputs
                .iter()
                .map(|output| output.to_ascii_lowercase().matches(needle).count())
                .sum()
        };
        Self {
            mismatched: count("function control flow change detected (hash mismatch)"),
            missing: count("no profile data available for function"),
        }
    }

    pub(crate) fn sentence(self) -> String {
        if self.mismatched + self.missing == 0 {
            return "The optimisation profile of the release fits every compiled \
                    function.".to_owned();
        }
        format!(
            "The optimisation profile of the release does not fit {} functions: {} changed since \
             it was made, and {} are new to it. Those are compiled without it.",
            self.mismatched + self.missing,
            self.mismatched,
            self.missing
        )
    }
}

/// One compile to run, and what to call it.
struct Task {
    label: String,
    command: ToolCommand,
    bytes: u64,
}

impl<'a> Patch64Build<'a> {
    pub fn new(toolchain: &'a X64Toolchain, invoker: &'a dyn ToolInvoker) -> Self {
        Self {
            toolchain,
            invoker,
            parallelism: std::thread::available_parallelism().map_or(4, |n| n.get()),
        }
    }

    /// At most `jobs` compiles at once (the link is one process regardless).
    pub fn with_parallelism(mut self, jobs: usize) -> Self {
        self.parallelism = jobs.max(1);
        self
    }

    /// Build the DLL `request` describes and write it to `request.output_path`.
    pub fn run(
        &self,
        request: &Patch64BuildRequest,
        progress: &ProgressReporter,
    ) -> Result<(), ToolchainError> {
        let started = Instant::now();
        let source_root = &request.source_root;
        let build_dir = fresh_build_dir(request)?;
        let mut log = BuildLog::create(build_dir.join("build.log"))?;

        progress.report(Stage::Build, "Checking the source code of the 64-bit patch.");
        let locked = source::check_locked(source_root, request.mods.is_some())?;
        let major = source::resolve_major_civs(source_root, request.forty_three_civs)?;
        let version = source::version_string(&locked, &major, request.mods.as_ref());
        let markers = source::marker_defines(source_root, request.marker_defines.as_deref());
        let sources = source::with_added(
            source::source_list(source_root)?,
            source_root,
            request.mods.as_ref(),
        )?;
        let release = read_runtime(&request.runtime_dir)?;
        log.section(
            "source",
            &format!(
                "source {}\ncommit {} ({} files, fingerprint {} {})\nversion string {version}\n\
                 major civilizations {} ({})\nmarker defines {}\nC++ standard {}\n\
                 toolchain {}\nSOURCE_DATE_EPOCH {SOURCE_DATE_EPOCH}\nsources 1 PCH + {}\n",
                source_root.display(),
                locked.commit,
                locked.files,
                if request.mods.is_some() {
                    "not compared, mods are merged in, with"
                } else {
                    "matches"
                },
                source::LOCK_FILE,
                major.count,
                major.define.as_deref().unwrap_or("no /D"),
                markers.join(" "),
                request.cpp_standard.token(),
                self.toolchain.identity(),
                sources.len(),
            ),
        )?;

        let sys_include = self.source_case_aliases(source_root, &build_dir, &mut log)?;

        // Which compiler and which C++, said where a developer compiling reads.
        progress.report(
            Stage::Build,
            format!(
                "The compiler is Clang {}, and the code is built as {}.",
                crate::pinned::x64::LLVM_VERSION,
                request.cpp_standard.token().replacen('c', "C", 1)
            ),
        );
        progress.report(
            Stage::Build,
            "Making import libraries for the runtime libraries of the patch.",
        );
        let stubs = build_dir.join("stubs");
        self.import_libraries(&request.runtime_dir, &stubs, &mut log)?;

        let libraries = self.stubs(source_root, &stubs, &sys_include, &mut log, progress)?;

        let out = build_dir.join("dll");
        let objects = self.compile_dll(
            request,
            &out,
            &version,
            major.define.clone(),
            markers,
            &sources,
            &sys_include,
            &mut log,
            progress,
        )?;

        let marker = match &request.profile {
            Some(profile) => Some(self.profile_marker(profile, &out, &mut log)?),
            None => None,
        };
        let dll = self.link(
            source_root,
            &out,
            &objects,
            marker.as_deref(),
            &libraries,
            &mut log,
            progress,
        )?;

        let summary = verify::against_release(&dll, &release, &mut log)?;
        // Copied beside and renamed into place: a DLL found there is reused as built and
        // checked without another look, so a copy cut short - a full disk after the link, the
        // installer closed - was reused, and the patch's hashes rewritten to match it, at every
        // install after (found 2026-12-05).
        let mut partial = request.output_path.as_os_str().to_owned();
        partial.push(".partial");
        let partial = std::path::PathBuf::from(partial);
        fs::copy(&dll, &partial)
            .map_err(|error| io_error("copy the built DLL", &partial, &error))
            .and_then(|_| {
                fs::rename(&partial, &request.output_path).map_err(|error| {
                    io_error("copy the built DLL", &request.output_path, &error)
                })
            })
            .inspect_err(|_| {
                let _ = fs::remove_file(&partial);
            })?;
        progress.report(
            Stage::Build,
            format!(
                "The 64-bit DLL is built and checked in {} ({summary}).",
                crate::download::human_duration(started.elapsed())
            ),
        );
        Ok(())
    }

    /// The case aliases the sources need, and with them the whole system include path.
    fn source_case_aliases(
        &self,
        source_root: &Path,
        build_dir: &Path,
        log: &mut BuildLog,
    ) -> Result<Vec<PathBuf>, ToolchainError> {
        let mut sys_include = self.toolchain.include_dirs();
        if !case::needed() {
            return Ok(sys_include);
        }
        let real = sys_include.clone();
        let alias_dir = build_dir.join("case");
        fs::create_dir_all(&alias_dir)
            .map_err(|error| io_error("create the build folder", &alias_dir, &error))?;
        sys_include.push(self.toolchain.case_include_dir());
        let roots: Vec<PathBuf> = source::FINGERPRINT_DIRS
            .iter()
            .map(|dir| source_root.join(dir.trim_end_matches('/')))
            .chain(std::iter::once(source_root.join(flags::STUB_DIR)))
            .collect();
        let names = case::included_names(&roots)?;
        let index = case::CaseIndex::build(&real)?;
        let made = case::alias_includes(&names, &sys_include, &index, &alias_dir)?;
        let listed: Vec<String> = made
            .iter()
            .map(|(name, target)| format!("{name} -> {}", target.display()))
            .collect();
        log.section(
            "case aliases",
            &if listed.is_empty() {
                "none\n".to_owned()
            } else {
                listed.join("\n")
            },
        )?;
        sys_include.push(alias_dir);
        Ok(sys_include)
    }

    /// `build_implibs`: a `.def` per shipped DLL from its export table, then `lld-link /lib`.
    fn import_libraries(
        &self,
        runtime_dir: &Path,
        stubs: &Path,
        log: &mut BuildLog,
    ) -> Result<(), ToolchainError> {
        fs::create_dir_all(stubs)
            .map_err(|error| io_error("create the build folder", stubs, &error))?;
        for base in flags::SHIPPED_LIBS {
            let dll_name = format!("{base}.dll");
            let dll = runtime_dir.join(&dll_name);
            let image = read_image(&dll)?;
            let (def, data) = pe::import_def(&dll_name, &image).map_err(|detail| {
                runtime_unreadable(format!("{}: {detail}", dll.display()))
            })?;
            let def_path = stubs.join(format!("{base}.def"));
            fs::write(&def_path, &def)
                .map_err(|error| io_error("write an import definition", &def_path, &error))?;
            let output = self.run_tool(&ToolCommand {
                program: self.toolchain.lld_link_path(),
                args: vec![
                    "/lib".to_owned(),
                    format!("/def:{}", def_path.display()),
                    "/machine:x64".to_owned(),
                    format!("/out:{}", stubs.join(format!("{base}.lib")).display()),
                ],
                current_dir: stubs.to_path_buf(),
                env: Vec::new(),
                env_remove: strings(COMPILER_ENV_REMOVED),
            })?;
            log.section(
                &format!("import library {base}.lib"),
                &format!(
                    "{} exports ({data} DATA) from {}\n{}",
                    image.exports.len(),
                    dll.display(),
                    output.output
                ),
            )?;
            if !output.success {
                return Err(ToolchainError::new(
                    "Could not make the libraries the 64-bit DLL links against. The details are in \
                     the build log.",
                    format!(
                        "lld-link /lib /def:{} failed:\n{}\nfull log: {}",
                        def_path.display(),
                        excerpt(&output.output),
                        log.path().display()
                    ),
                ));
            }
        }
        Ok(())
    }

    /// `build_stubs.py --config release --crt MD`: every stub compiled, a pointer file per
    /// group, one library per group. Returns every library in the stubs folder, sorted, as the
    /// link takes them.
    fn stubs(
        &self,
        source_root: &Path,
        stubs: &Path,
        sys_include: &[PathBuf],
        log: &mut BuildLog,
        progress: &ProgressReporter,
    ) -> Result<Vec<PathBuf>, ToolchainError> {
        let stub_dir = source_root.join(flags::STUB_DIR);
        let patch_dir = source_root.join(flags::PATCH_DIR);
        let maps: [(&Path, &str); 3] = [
            (source_root, "VPSRC"),
            (stubs, "VPOUT"),
            (&patch_dir, "VPREPO"),
        ];
        let compile = |base: &[String], source: &Path, object: &Path| -> ToolCommand {
            // `build_stubs.source_cwd`: run from the first of these folders the source is in,
            // and name it relative to that.
            let (cwd, relative) = [source_root, stubs, patch_dir.as_path()]
                .into_iter()
                .find_map(|root| {
                    source
                        .strip_prefix(root)
                        .ok()
                        .map(|rest| (root.to_path_buf(), source::relative_slashed(rest, Path::new(""))))
                })
                .unwrap_or_else(|| (stubs.to_path_buf(), source.display().to_string()));
            let mut args = base.to_vec();
            args.extend(flags::repro_cl_args(&maps));
            args.extend(flags::objname_args(object, stubs));
            args.push(relative);
            args.push(format!("/Fo{}", object.display()));
            self.compiler_command(args, cwd)
        };

        let cpp_args = flags::stub_cpp_args(source_root, sys_include);
        let common_dir = stubs.join("obj").join("_common");
        let mut tasks = Vec::new();
        let mut common_objects = Vec::new();
        let mut group_objects: BTreeMap<&str, Vec<PathBuf>> = BTreeMap::new();
        let add = |source: PathBuf, object: PathBuf, tasks: &mut Vec<Task>| -> Result<(), ToolchainError> {
            ensure_dir(object.parent())?;
            tasks.push(Task {
                label: source::relative_slashed(&source, source_root),
                bytes: fs::metadata(&source).map(|m| m.len()).unwrap_or(0),
                command: compile(&cpp_args, &source, &object),
            });
            Ok(())
        };
        for source in cpp_files(&stub_dir.join("common"))? {
            let object = common_dir.join(object_name(&source));
            add(source, object.clone(), &mut tasks)?;
            common_objects.push(object);
        }
        for group in flags::STUB_GROUPS {
            let dir = stubs.join("obj").join(group);
            let mut objects = Vec::new();
            for source in cpp_files(&stub_dir.join(group))? {
                let object = dir.join(object_name(&source));
                add(source, object.clone(), &mut tasks)?;
                objects.push(object);
            }
            group_objects.insert(group, objects);
        }
        progress.report(
            Stage::Build,
            format!("Compiling stubs for the closed libraries ({} files).", tasks.len()),
        );
        self.run_all(&tasks, log, None)
            .map_err(|failed| compile_failed("library stubs", &failed, log))?;

        let imp_args = flags::imp_pointer_args(sys_include);
        let mut libraries = Vec::new();
        for group in flags::STUB_GROUPS {
            let own = group_objects.get(group).cloned().unwrap_or_default();
            let mut members = common_objects.clone();
            members.extend(own.iter().cloned());
            let mut names = BTreeSet::new();
            for object in &own {
                let bytes = fs::read(object)
                    .map_err(|error| io_error("read a compiled stub", object, &error))?;
                let defined = coff::defined_globals(&bytes).map_err(|detail| {
                    ToolchainError::new(
                        "The library stubs of the 64-bit DLL did not compile as expected. The \
                         details are in the build log.",
                        format!("{}: {detail}", object.display()),
                    )
                })?;
                names.extend(defined.into_iter().filter(|name| coff::wants_imp_pointer(name)));
            }
            if let Some(text) = coff::imp_pointer_source(&names) {
                let pointer_file = stubs.join("obj").join(group).join("_imp_pointers.c");
                ensure_dir(pointer_file.parent())?;
                fs::write(&pointer_file, text)
                    .map_err(|error| io_error("write a stub file", &pointer_file, &error))?;
                let object = pointer_file.with_extension("obj");
                let task = Task {
                    label: source::relative_slashed(&pointer_file, stubs),
                    command: compile(&imp_args, &pointer_file, &object),
                    bytes: 0,
                };
                self.run_all(std::slice::from_ref(&task), log, None)
                    .map_err(|failed| compile_failed("library stubs", &failed, log))?;
                log.section(
                    &format!("{group}: {} __imp_ pointers", names.len()),
                    "",
                )?;
                members.push(object);
            }
            let library = stubs.join(format!("{group}.lib"));
            let mut args = vec![
                "/lib".to_owned(),
                "/nologo".to_owned(),
                "/machine:x64".to_owned(),
                format!("/out:{}", flags::relative_path(&library, stubs)),
            ];
            args.extend(members.iter().map(|member| flags::relative_path(member, stubs)));
            let output = self.run_tool(&ToolCommand {
                program: self.toolchain.lld_link_path(),
                args,
                current_dir: stubs.to_path_buf(),
                env: Vec::new(),
                env_remove: strings(COMPILER_ENV_REMOVED),
            })?;
            log.section(&format!("{group}.lib ({} objects)", members.len()), &output.output)?;
            if !output.success {
                return Err(ToolchainError::new(
                    "The library stubs of the 64-bit DLL did not compile as expected. The details \
                     are in the build log.",
                    format!("archiving {}:\n{}", library.display(), excerpt(&output.output)),
                ));
            }
            libraries.push(library);
        }
        libraries.extend(
            flags::SHIPPED_LIBS
                .iter()
                .map(|base| stubs.join(format!("{base}.lib"))),
        );
        // `sorted(stubs.glob('*.lib'))`: by name, byte for byte.
        libraries.sort();
        Ok(libraries)
    }

    /// The PCH, then every source through it in parallel. Returns the objects in link order.
    #[allow(clippy::too_many_arguments)]
    fn compile_dll(
        &self,
        request: &Patch64BuildRequest,
        out: &Path,
        version: &str,
        major_define: Option<String>,
        marker_defines: Vec<String>,
        sources: &[String],
        sys_include: &[PathBuf],
        log: &mut BuildLog,
        progress: &ProgressReporter,
    ) -> Result<Vec<PathBuf>, ToolchainError> {
        let source_root = &request.source_root;
        let generated = out.join("gen");
        fs::create_dir_all(&generated)
            .map_err(|error| io_error("create the build folder", &generated, &error))?;
        let commit_id = generated.join("commit_id.inc");
        fs::write(&commit_id, commit_id_contents(version))
            .map_err(|error| io_error("write the version file", &commit_id, &error))?;
        let overlay = generated.join("vfsoverlay.yaml");
        fs::write(&overlay, overlay_contents(&source_root_spellings(source_root), &commit_id))
            .map_err(|error| io_error("write the version overlay", &overlay, &error))?;

        let base = flags::dll_cl_args(&flags::DllCompile {
            standard: request.cpp_standard,
            source_root,
            generated: &generated,
            overlay: &overlay,
            major_define,
            marker_defines,
            sys_include,
            profile: request.profile.as_deref(),
        });
        log.section("clang-cl", &base.join(" "))?;

        let pch = out.join(flags::PCH);
        let task = |source: &str, mode: &str| -> Result<(Task, PathBuf), ToolchainError> {
            let object = object_path(out, source);
            ensure_dir(object.parent())?;
            let mut args = base.clone();
            args.extend(flags::objname_args(&object, out));
            args.push(source.to_owned());
            args.push(format!("/Fo{}", object.display()));
            args.push(format!("{mode}{}", flags::PCH_H));
            args.push(format!("/Fp{}", pch.display()));
            Ok((
                Task {
                    label: source.to_owned(),
                    bytes: fs::metadata(source_root.join(source)).map(|m| m.len()).unwrap_or(0),
                    command: self.compiler_command(args, source_root.clone()),
                },
                object,
            ))
        };

        progress.report(Stage::Build, "Compiling the precompiled header of the 64-bit DLL.");
        let compile_started = Instant::now();
        let (pch_task, pch_object) = task(flags::PCH_CPP, "/Yc")?;
        self.run_all(std::slice::from_ref(&pch_task), log, None)
            .map_err(|failed| compile_failed("DLL", &failed, log))?;

        let mut tasks = Vec::with_capacity(sources.len());
        let mut objects = vec![pch_object];
        for source in sources {
            let (task, object) = task(source, "/Yu")?;
            tasks.push(task);
            objects.push(object);
        }
        let outputs = self
            .run_all(&tasks, log, Some(progress))
            .map_err(|failed| compile_failed("DLL", &failed, log))?;
        if request.profile.is_some() {
            let fit = ProfileFit::of(&outputs);
            log.section("profile", &format!("{}\n", fit.sentence()))?;
            progress.report(Stage::Build, fit.sentence());
        }
        log.section(
            "compiled",
            &format!(
                "{} sources in {}\n",
                sources.len() + 1,
                crate::download::human_duration(compile_started.elapsed())
            ),
        )?;
        Ok(objects)
    }

    /// The marker a DLL compiled with a profile carries: a small data section naming the
    /// profile's SHA-256, as `build.py`'s `release-pgo` adds. Returns its object.
    fn profile_marker(
        &self,
        profile: &Path,
        out: &Path,
        log: &mut BuildLog,
    ) -> Result<PathBuf, ToolchainError> {
        let generated = out.join("gen");
        let sha256 = crate::download::hash_file(profile)?;
        let source = generated.join(flags::PROFILE_MARKER_C);
        fs::write(&source, flags::profile_marker_source(&sha256))
            .map_err(|error| io_error("write the profile marker", &source, &error))?;
        let task = Task {
            label: flags::PROFILE_MARKER_C.to_owned(),
            bytes: 0,
            command: self.compiler_command(flags::profile_marker_cl_args(), generated.clone()),
        };
        self.run_all(std::slice::from_ref(&task), log, None)
            .map_err(|failed| compile_failed("DLL", &failed, log))?;
        log.section("profile marker", &format!("profile sha256 {sha256}\n"))?;
        Ok(generated.join(flags::PROFILE_MARKER_OBJ))
    }

    /// The one full-LTO link, from a response file, in the DLL's build folder.
    #[allow(clippy::too_many_arguments)]
    fn link(
        &self,
        source_root: &Path,
        out: &Path,
        objects: &[PathBuf],
        profile_marker: Option<&Path>,
        libraries: &[PathBuf],
        log: &mut BuildLog,
        progress: &ProgressReporter,
    ) -> Result<PathBuf, ToolchainError> {
        let def = out.join("CvGameCoreDLL.def");
        fs::copy(source_root.join(flags::DEF_FILE), &def)
            .map_err(|error| io_error("copy the DLL's export list", &def, &error))?;
        let response = out.join("link.rsp");
        fs::write(
            &response,
            flags::link_response(&flags::Link {
                out,
                objects,
                profile_marker,
                libraries,
            }),
        )
        .map_err(|error| io_error("write the linker response file", &response, &error))?;
        let temporary = out.join("tmp");
        fs::create_dir_all(&temporary)
            .map_err(|error| io_error("create the build folder", &temporary, &error))?;
        let lib = self
            .toolchain
            .lib_dirs()
            .iter()
            .map(|dir| dir.display().to_string())
            .collect::<Vec<_>>()
            .join(";");
        let temporary = temporary.display().to_string();

        progress.report(
            Stage::Build,
            "Linking the 64-bit DLL. This shows no progress until it is done, which takes 5 to 10 \
             minutes and up to 8 GB of memory.",
        );
        let started = Instant::now();
        // The longest wait of the whole install: a cancel ends it at once.
        let output = self.run_tool_until(&ToolCommand {
            program: self.toolchain.lld_link_path(),
            args: vec!["@link.rsp".to_owned()],
            current_dir: out.to_path_buf(),
            env: vec![
                ("LIB".to_owned(), lib),
                ("TMPDIR".to_owned(), temporary.clone()),
                ("TEMP".to_owned(), temporary.clone()),
                ("TMP".to_owned(), temporary),
            ],
            env_remove: strings(LINKER_ENV_REMOVED),
        }, progress)?;
        log.section(
            &format!(
                "lld-link ({})",
                crate::download::human_duration(started.elapsed())
            ),
            &output.output,
        )?;
        if !output.success {
            return Err(ToolchainError::new(
                "The 64-bit DLL compiled but did not link. The full linker output is saved in \
                 the build log.",
                format!(
                    "lld-link failed:\n{}\nfull log: {}",
                    excerpt(&output.output),
                    log.path().display()
                ),
            ));
        }
        Ok(out.join(format!("{}.dll", flags::CORE_DLL)))
    }

    fn compiler_command(&self, args: Vec<String>, current_dir: PathBuf) -> ToolCommand {
        ToolCommand {
            program: self.toolchain.clang_cl_path(),
            args,
            current_dir,
            env: vec![(
                "SOURCE_DATE_EPOCH".to_owned(),
                SOURCE_DATE_EPOCH.to_owned(),
            )],
            env_remove: strings(COMPILER_ENV_REMOVED),
        }
    }

    /// Run `tasks`, at most [`Self::parallelism`] at a time and the largest first, every
    /// output into the log in the tasks' order. `Err` names the first that failed, with its
    /// output.
    fn run_all(
        &self,
        tasks: &[Task],
        log: &mut BuildLog,
        progress: Option<&ProgressReporter>,
    ) -> Result<Vec<String>, (String, String)> {
        let results: Vec<OnceLock<Result<ToolOutput, String>>> =
            tasks.iter().map(|_| OnceLock::new()).collect();
        let mut order: Vec<usize> = (0..tasks.len()).collect();
        order.sort_by_key(|&index| std::cmp::Reverse(tasks[index].bytes));
        let next = AtomicUsize::new(0);
        let done = AtomicUsize::new(0);
        let workers = self.parallelism.clamp(1, tasks.len().max(1));
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    while let Some(&index) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
                        let task = &tasks[index];
                        let result = match progress {
                            Some(progress) => self
                                .invoker
                                .run_until(&task.command, progress.interrupt_flag()),
                            None => self.invoker.run(&task.command),
                        };
                        let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
                        if let Some(progress) = progress {
                            progress.report(
                                Stage::Build,
                                format!("Compiled {} ({finished} of {}).", task.label, tasks.len()),
                            );
                        }
                        let _ = results[index].set(result);
                    }
                });
            }
        });
        let mut failed = None;
        let mut outputs = Vec::with_capacity(tasks.len());
        for (task, result) in tasks.iter().zip(&results) {
            let (success, output) = match result.get() {
                Some(Ok(output)) => (output.success, output.output.clone()),
                Some(Err(error)) => (false, error.clone()),
                None => (false, "never ran".to_owned()),
            };
            let _ = log.section(&task.label, &output);
            if !success && failed.is_none() {
                failed = Some((task.label.clone(), output.clone()));
            }
            outputs.push(output);
        }
        failed.map_or(Ok(outputs), Err)
    }

    fn run_tool(&self, command: &ToolCommand) -> Result<ToolOutput, ToolchainError> {
        self.run_tool_until(command, &ProgressReporter::silent())
    }

    /// [`Self::run_tool`] for a tool that runs long enough to be worth cancelling: the link.
    fn run_tool_until(
        &self,
        command: &ToolCommand,
        progress: &ProgressReporter,
    ) -> Result<ToolOutput, ToolchainError> {
        let ran = self.invoker.run_until(command, progress.interrupt_flag());
        ToolchainError::if_cancelled(progress)?;
        ran.map_err(|detail| {
            ToolchainError::new(
                "The 64-bit build tools would not start, and may be damaged. Press 'Clear stored \
                 data' under 'More options', 'Storage', then try again.",
                detail,
            )
        })
    }
}

/// The runtime folder's own DLL, parsed - read before anything is compiled, so a missing or
/// unreadable one fails in seconds rather than after the link.
fn read_runtime(runtime_dir: &Path) -> Result<pe::Image, ToolchainError> {
    for base in flags::SHIPPED_LIBS {
        let dll = runtime_dir.join(format!("{base}.dll"));
        if !dll.is_file() {
            return Err(runtime_unreadable(format!("{} is missing", dll.display())));
        }
    }
    read_image(&runtime_dir.join(RELEASE_DLL))
}

fn read_image(path: &Path) -> Result<pe::Image, ToolchainError> {
    let bytes = fs::read(path).map_err(|error| {
        runtime_unreadable(format!("cannot read {}: {error}", path.display()))
    })?;
    pe::parse(&bytes).map_err(|detail| runtime_unreadable(format!("{}: {detail}", path.display())))
}

fn runtime_unreadable(detail: String) -> ToolchainError {
    ToolchainError::new(
        "The libraries of the 64-bit patch could not be read, so the DLL cannot be built. \
         Installing the 64-bit patch again restores them.",
        detail,
    )
}

/// `<output's folder>/patch64-build`, emptied.
fn fresh_build_dir(request: &Patch64BuildRequest) -> Result<PathBuf, ToolchainError> {
    let parent = request.output_path.parent().ok_or_else(|| {
        ToolchainError::new(
            "The build folder of the installer cannot be used.",
            format!("output path {} has no parent", request.output_path.display()),
        )
    })?;
    let dir = parent.join(BUILD_DIR);
    if dir.exists() {
        fs::remove_dir_all(&dir)
            .map_err(|error| io_error("clear the previous build", &dir, &error))?;
    }
    fs::create_dir_all(&dir).map_err(|error| io_error("create the build folder", &dir, &error))?;
    Ok(dir)
}

/// `<out>/obj/<source path>.obj`, as the patch's `obj_path`.
fn object_path(out: &Path, source: &str) -> PathBuf {
    let mut object = out.join("obj").join(source);
    object.set_extension("obj");
    object
}

fn object_name(source: &Path) -> String {
    let stem = source
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default();
    format!("{stem}.obj")
}

/// The `.cpp` files directly in `dir`, sorted - `sorted(dir.glob('*.cpp'))`. A folder that is
/// not there has none.
fn cpp_files(dir: &Path) -> Result<Vec<PathBuf>, ToolchainError> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io_error("list the stub sources", dir, &error)),
    };
    let mut files: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|e| e == "cpp"))
        .collect();
    files.sort();
    Ok(files)
}

fn ensure_dir(dir: Option<&Path>) -> Result<(), ToolchainError> {
    if let Some(dir) = dir {
        fs::create_dir_all(dir).map_err(|error| io_error("create the build folder", dir, &error))?;
    }
    Ok(())
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|item| (*item).to_owned()).collect()
}

/// The generated `commit_id.inc`: the text `build.py` writes, with the version string limited
/// to characters that cannot end the literal.
fn commit_id_contents(version: &str) -> String {
    let sanitized: String = version
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | '+' | ' ') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!(
        "const char CURRENT_GAMECORE_VERSION[] = \"{sanitized}\"; //autogenerated by tools/x64-dll/build.py, do not commit this file!\n"
    )
}

/// The VFS overlay that shows `commit_id` as `<source>/commit_id.inc` - what
/// `#include "../commit_id.inc"` from `CvGameCoreDLL_Expansion2/` opens - for each spelling of
/// the source root. JSON, which clang's overlay reader takes; every string escaped.
fn overlay_contents(source_roots: &[PathBuf], commit_id: &Path) -> String {
    let quote = |path: &Path| {
        let mut text = String::from("\"");
        for c in path.display().to_string().chars() {
            match c {
                '"' => text.push_str("\\\""),
                '\\' => text.push_str("\\\\"),
                c if (c as u32) < 0x20 => text.push_str(&format!("\\u{:04x}", c as u32)),
                c => text.push(c),
            }
        }
        text.push('"');
        text
    };
    let roots: Vec<String> = source_roots
        .iter()
        .map(|root| {
            format!(
                "{{\"name\": {}, \"type\": \"directory\", \"contents\": [{{\"name\": \"commit_id.inc\", \
                 \"type\": \"file\", \"external-contents\": {}}}]}}",
                quote(root),
                quote(commit_id)
            )
        })
        .collect();
    format!(
        "{{\"version\": 0, \"case-sensitive\": \"false\", \"roots\": [\n {}\n]}}\n",
        roots.join(",\n ")
    )
}

/// The source root as given, and - where symlinks are resolved in the paths clang builds from
/// its working folder - as the operating system reports it.
fn source_root_spellings(source_root: &Path) -> Vec<PathBuf> {
    let mut spellings = vec![source_root.to_path_buf()];
    if !cfg!(windows)
        && let Ok(canonical) = source_root.canonicalize()
        && canonical != source_root
    {
        spellings.push(canonical);
    }
    spellings
}

fn compile_failed(what: &str, failed: &(String, String), log: &BuildLog) -> ToolchainError {
    ToolchainError::new(
        format!(
            "The 64-bit {what} did not compile. The full compiler output is saved in the build \
             log."
        ),
        format!(
            "{} failed to compile:\n{}\nfull log: {}",
            failed.0,
            excerpt(&failed.1),
            log.path().display()
        ),
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests;
