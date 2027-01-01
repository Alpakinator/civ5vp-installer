//! The whole 64-bit build against a fake compiler and linker: the orchestration, the files it
//! writes, the commands it runs and how it fails. The real one is `tests/real_patch64_build.rs`.

use super::*;
use crate::build64::coff::tests::object as coff_object;
use crate::build64::pe::tests::Fixture as PeFixture;
use crate::x64::X64Cache;
use civ5vp_core::{CppStandard, FortyThreeCivs};
use std::sync::Mutex;

const RELEASE_EXPORTS: &[&str] = &["DllGetGameContext", "DllGetOutOfProcessInterfaceVersion"];
const DATABASE: &str = "CvGameDatabase_x64.dll";

/// Writes what each tool would have written, and remembers every command.
struct FakeTools {
    calls: Mutex<Vec<ToolCommand>>,
    /// The DLL the "linker" produces.
    linked: Vec<u8>,
    /// A source whose compile fails.
    failing: Option<&'static str>,
}

impl FakeTools {
    fn new(linked: Vec<u8>) -> Self {
        Self {
            calls: Mutex::new(Vec::new()),
            linked,
            failing: None,
        }
    }

    fn calls(&self) -> Vec<ToolCommand> {
        self.calls.lock().unwrap().clone()
    }
}

fn arg_value<'a>(args: &'a [String], prefix: &str) -> Option<&'a str> {
    args.iter().find_map(|arg| arg.strip_prefix(prefix))
}

impl ToolInvoker for FakeTools {
    fn run(&self, command: &ToolCommand) -> Result<ToolOutput, String> {
        self.calls.lock().unwrap().push(command.clone());
        let args = &command.args;
        let write = |path: &Path, bytes: &[u8]| {
            let path = command.current_dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        };
        let name = command.program.file_name().unwrap().to_string_lossy();
        if name.starts_with("clang-cl") {
            if let Some(failing) = self.failing
                && args.iter().any(|arg| arg.ends_with(failing))
            {
                return Ok(ToolOutput {
                    success: false,
                    output: format!("{failing}(1,1): error: expected ';'\n"),
                });
            }
            let object = PathBuf::from(arg_value(args, "/Fo").unwrap());
            if args.iter().any(|arg| arg == "/Z7") {
                // A stub: plain COFF, one C++ symbol named after the source.
                let source = &args[args.len() - 2];
                let stem = Path::new(source).file_stem().unwrap().to_string_lossy();
                let symbol = format!("?Stub{stem}@@YAXXZ");
                write(&object, &coff_object(&[(symbol.as_str(), 1, 2, 0)], false));
            } else {
                write(&object, b"BC\xC0\xDE bitcode");
            }
            if args.iter().any(|arg| arg.starts_with("/Yc")) {
                write(Path::new(arg_value(args, "/Fp").unwrap()), b"pch");
            }
            return Ok(ToolOutput {
                success: true,
                output: String::new(),
            });
        }
        if args.first().map(String::as_str) == Some("/lib") {
            write(Path::new(arg_value(args, "/out:").unwrap()), b"!<arch>\n");
        } else {
            let response =
                fs::read_to_string(command.current_dir.join(args[0].trim_start_matches('@')))
                    .unwrap();
            let out = response
                .lines()
                .find_map(|line| line.strip_prefix("/OUT:"))
                .unwrap()
                .trim_matches('"');
            write(Path::new(out), &self.linked);
        }
        Ok(ToolOutput {
            success: true,
            output: "lld-link: done\n".to_owned(),
        })
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    toolchain: X64Toolchain,
}

fn write(root: &Path, relative: &str, contents: &[u8]) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn release_dll(exports: &[&'static str], database: &[&'static str]) -> Vec<u8> {
    PeFixture::dll(exports, &[(DATABASE, database), ("KERNEL32.dll", &["Sleep"])]).build()
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();

    let cache = X64Cache::inside(&root.join("toolchain"));
    let sysroot = cache.sysroot();
    write(&sysroot, "msvc/include/vector", b"");
    write(&sysroot, "sdk/Include/10.0.26100/um/mmsystem.h", b"");
    write(&sysroot, "sdk/Include/10.0.26100/um/Windows.h", b"");
    fs::create_dir_all(cache.llvm_root()).unwrap();
    let toolchain = cache.mark_complete().unwrap();

    let source = root.join("source");
    write(
        &source,
        "build_vp_clang.py",
        b"CPP = [\n    'CvGameCoreDLL_Expansion2\\\\CvUnit.cpp',\n    \
          'CvGameCoreDLL_Expansion2\\\\Lua\\\\CvLuaArea.cpp',\n]\n",
    );
    write(
        &source,
        "CvGameCoreDLL_Expansion2/CvUnit.cpp",
        b"#include \"CvGameCoreDLLPCH.h\"\nint unit;\n",
    );
    write(&source, "CvGameCoreDLL_Expansion2/Lua/CvLuaArea.cpp", b"int area;\n");
    write(
        &source,
        "CvGameCoreDLL_Expansion2/_precompile.cpp",
        b"#include \"CvGameCoreDLLPCH.h\"\n",
    );
    write(
        &source,
        "CvGameCoreDLL_Expansion2/CvGameCoreDLLPCH.h",
        b"#include <windows.h>\n",
    );
    write(&source, "CvGameCoreDLL_Expansion2/CvGameCoreDLL.def", b"EXPORTS\n");
    write(&source, "CvGameCoreDLL_Expansion2/VP64RenderEvents.h", b"");
    write(
        &source,
        "FirePlace/include/FireWorks/FTimer.h",
        b"#include <MMSystem.h>\n",
    );
    write(
        &source,
        source::MAJOR_CIVS_HEADER,
        b"// #define MOD_GLOBAL_MAX_MAJOR_CIVS (43)\n",
    );
    write(
        &source,
        "64bit/tools/x64-dll/closedlib-stubs/common/CvStubCommon.cpp",
        b"",
    );
    write(
        &source,
        "64bit/tools/x64-dll/closedlib-stubs/FireWorks/FTimer.cpp",
        b"",
    );
    write(
        &source,
        "64bit/tools/x64-dll/closedlib-stubs/lua51/LuaStub.cpp",
        b"",
    );
    let (hash, files) = source::fingerprint(&source).unwrap();
    write(
        &source,
        source::LOCK_FILE,
        format!(
            "commit = abc123\ndescribe = Release-9.9-1-gabc123\nfingerprint = v1 {hash} {files} files\n"
        )
        .as_bytes(),
    );

    let runtime = root.join("VP64");
    write(
        &runtime,
        RELEASE_DLL,
        &release_dll(RELEASE_EXPORTS, &["?a@@YAXXZ", "?b@@YAXXZ"]),
    );
    let mut lua = PeFixture::dll(&["lua_call"], &[]);
    lua.exports.push((Some("luaO_nilobject_"), false));
    write(&runtime, "lua51_x64.dll", &lua.build());
    write(
        &runtime,
        "CvGameDatabase_x64.dll",
        &PeFixture::dll(&["?a@@YAXXZ"], &[]).build(),
    );
    write(
        &runtime,
        "CvLocalization_x64.dll",
        &PeFixture::dll(&["?l@@YAXXZ"], &[]).build(),
    );
    fs::create_dir_all(root.join("out")).unwrap();

    Fixture {
        _dir: dir,
        root,
        toolchain,
    }
}

fn request(
    fixture: &Fixture,
    standard: CppStandard,
    civs: FortyThreeCivs,
) -> Patch64BuildRequest {
    Patch64BuildRequest {
        source_root: fixture.root.join("source"),
        runtime_dir: fixture.root.join("VP64"),
        forty_three_civs: civs,
        mods: None,
        cpp_standard: standard,
        profile: None,
        marker_defines: None,
        output_path: fixture.root.join("out/CvGameCore_Expansion2_x64.dll"),
    }
}

fn good_dll() -> Vec<u8> {
    release_dll(RELEASE_EXPORTS, &["?a@@YAXXZ"])
}

fn build_dir(fixture: &Fixture) -> PathBuf {
    fixture.root.join("out").join(BUILD_DIR)
}

#[test]
fn a_build_runs_the_recipe_in_order_and_delivers_a_checked_dll() {
    let fixture = fixture();
    let tools = FakeTools::new(good_dll());
    let request = request(&fixture, CppStandard::Cpp14, FortyThreeCivs::Disabled);

    Patch64Build::new(&fixture.toolchain, &tools)
        .with_parallelism(2)
        .run(&request, &ProgressReporter::silent())
        .unwrap_or_else(|error| panic!("{}\n{}", error.message(), error.detail()));

    assert_eq!(fs::read(&request.output_path).unwrap(), good_dll());
    let calls = tools.calls();
    let source_root = request.source_root.clone();
    let stubs = build_dir(&fixture).join("stubs");
    let out = build_dir(&fixture).join("dll");

    // 1. The three import libraries, from `.def`s that mark data.
    for (call, base) in calls[..3].iter().zip(flags::SHIPPED_LIBS) {
        assert_eq!(call.args[0], "/lib");
        assert_eq!(
            call.args[1],
            format!("/def:{}", stubs.join(format!("{base}.def")).display())
        );
        assert_eq!(call.args[2], "/machine:x64");
    }
    assert_eq!(
        fs::read_to_string(stubs.join("lua51_x64.def")).unwrap(),
        "LIBRARY lua51_x64.dll\nEXPORTS\n    lua_call\n    luaO_nilobject_ DATA\n"
    );

    // 2. The stubs: from the source root, by relative name, with the epoch and without the
    // caller's compiler variables.
    let stub_compiles: Vec<&ToolCommand> = calls[3..6].iter().collect();
    let names: BTreeSet<&str> = stub_compiles
        .iter()
        .map(|call| call.args[call.args.len() - 2].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "64bit/tools/x64-dll/closedlib-stubs/FireWorks/FTimer.cpp",
            "64bit/tools/x64-dll/closedlib-stubs/common/CvStubCommon.cpp",
            "64bit/tools/x64-dll/closedlib-stubs/lua51/LuaStub.cpp",
        ]
        .into()
    );
    for call in &stub_compiles {
        assert_eq!(call.current_dir, source_root);
        assert!(call.args.contains(&"/std:c++14".to_owned()));
        assert!(call.env.contains(&(
            "SOURCE_DATE_EPOCH".to_owned(),
            SOURCE_DATE_EPOCH.to_owned()
        )));
        assert!(call.env_remove.contains(&"INCLUDE".to_owned()));
        assert!(call.args.contains(&format!(
            "/clang:-ffile-prefix-map={}=VPOUT",
            stubs.display()
        )));
    }
    // The pointer file holds the group's own symbol, not the common one's.
    let pointers = fs::read_to_string(stubs.join("obj/FireWorks/_imp_pointers.c")).unwrap();
    assert!(pointers.contains("__imp_?StubFTimer@@YAXXZ"), "{pointers}");
    assert!(!pointers.contains("CvStubCommon"), "{pointers}");
    let pointer_compile = calls
        .iter()
        .find(|call| {
            call.args
                .iter()
                .any(|arg| arg == "obj/FireWorks/_imp_pointers.c")
        })
        .unwrap();
    assert_eq!(pointer_compile.current_dir, stubs);
    assert!(pointer_compile.args.contains(&"/TC".to_owned()));
    // One library per group, the common objects in each.
    let archive = calls
        .iter()
        .find(|call| call.args.iter().any(|arg| arg == "/out:FireWorks.lib"))
        .unwrap();
    assert_eq!(
        &archive.args[4..],
        [
            "obj/_common/CvStubCommon.obj",
            "obj/FireWorks/FTimer.obj",
            "obj/FireWorks/_imp_pointers.obj"
        ]
    );

    // 3. The DLL: the PCH first, then the sources through it, from the source root.
    let dll_compiles: Vec<&ToolCommand> = calls
        .iter()
        .filter(|call| call.args.iter().any(|arg| arg.starts_with("/Fp")))
        .collect();
    assert_eq!(dll_compiles.len(), 3);
    assert!(dll_compiles[0].args.contains(&format!("/Yc{}", flags::PCH_H)));
    assert!(dll_compiles[0].args.contains(&flags::PCH_CPP.to_owned()));
    for call in &dll_compiles[1..] {
        assert!(call.args.contains(&format!("/Yu{}", flags::PCH_H)));
        assert_eq!(call.current_dir, source_root);
        assert!(call.args.contains(&"/DVP64_RENDER_EVENTS".to_owned()));
        assert!(!call.args.iter().any(|arg| arg.contains("MAJOR_CIVS")));
    }
    assert_eq!(
        fs::read_to_string(out.join("gen/commit_id.inc")).unwrap(),
        "const char CURRENT_GAMECORE_VERSION[] = \"Release-9.9-1-gabc123 Copy\"; \
         //autogenerated by tools/x64-dll/build.py, do not commit this file!\n"
    );
    let overlay = fs::read_to_string(out.join("gen/vfsoverlay.yaml")).unwrap();
    // As JSON writes a path: a backslash of Windows doubled.
    let named = source_root.display().to_string().replace('\\', "\\\\");
    assert!(overlay.contains(&format!("\"name\": \"{named}\"")), "{overlay}");

    // 4. The link, last, from the DLL's folder with the sysroot as LIB.
    let link = calls.last().unwrap();
    assert_eq!(link.args, ["@link.rsp"]);
    assert_eq!(link.current_dir, out);
    let lib = &link.env.iter().find(|(key, _)| key == "LIB").unwrap().1;
    assert!(lib.contains("msvc"), "{lib}");
    assert!(link.env_remove.contains(&"SOURCE_DATE_EPOCH".to_owned()));
    let response = fs::read_to_string(out.join("link.rsp")).unwrap();
    assert!(
        response.contains(
            "\"obj/CvGameCoreDLL_Expansion2/_precompile.obj\"\n\
             \"obj/CvGameCoreDLL_Expansion2/CvUnit.obj\"\n\
             \"obj/CvGameCoreDLL_Expansion2/Lua/CvLuaArea.obj\"\n"
        ),
        "{response}"
    );
    assert!(
        response.contains("\"../stubs/CvGameCoreDLLUtil.lib\"\n\"../stubs/CvGameDatabase_x64.lib\"\n"),
        "{response}"
    );
    assert!(out.join("CvGameCoreDLL.def").is_file());

    // The case alias the sources needed, on a case-sensitive file system.
    if case::needed() {
        assert!(build_dir(&fixture).join("case/MMSystem.h").exists());
    }
    let log = fs::read_to_string(build_dir(&fixture).join("build.log")).unwrap();
    assert!(log.contains("check against the release's DLL"), "{log}");
    assert!(
        log.contains("version string Release-9.9-1-gabc123 Copy"),
        "{log}"
    );
}

#[test]
fn the_43_civ_cpp23_build_gets_its_define_standard_switches_and_tag() {
    let fixture = fixture();
    let tools = FakeTools::new(good_dll());
    let request = request(&fixture, CppStandard::Cpp23, FortyThreeCivs::Enabled);

    Patch64Build::new(&fixture.toolchain, &tools)
        .run(&request, &ProgressReporter::silent())
        .unwrap();

    let calls = tools.calls();
    let pch = calls
        .iter()
        .find(|call| call.args.iter().any(|arg| arg.starts_with("/Yc")))
        .unwrap();
    for wanted in [
        "/std:c++23preview",
        "/DMOD_GLOBAL_MAX_MAJOR_CIVS=43",
        "/D_HAS_TR1_NAMESPACE=1",
        "/D_HAS_STD_BYTE=0",
        "/Zc:twoPhase-",
        "/D_ENFORCE_MATCHING_ALLOCATORS=0",
    ] {
        assert!(pch.args.contains(&wanted.to_owned()), "{wanted}");
    }
    // The stubs stay C++14 and never see the define.
    let stub = calls
        .iter()
        .find(|call| call.args.contains(&"/Z7".to_owned()))
        .unwrap();
    assert!(stub.args.contains(&"/std:c++14".to_owned()));
    assert!(!stub.args.iter().any(|arg| arg.contains("MAJOR_CIVS")));
    let commit_id =
        fs::read_to_string(build_dir(&fixture).join("dll/gen/commit_id.inc")).unwrap();
    assert!(
        commit_id.contains("\"Release-9.9-1-gabc123+m43 Copy\""),
        "{commit_id}"
    );
}

/// A build says which compiler and which C++ it is, where a developer compiling reads it.
#[test]
fn a_build_names_its_compiler_and_its_cpp() {
    let fixture = fixture();
    let tools = FakeTools::new(good_dll());
    let request = request(&fixture, CppStandard::Cpp20, FortyThreeCivs::Disabled);
    let (sender, events) = std::sync::mpsc::channel();

    Patch64Build::new(&fixture.toolchain, &tools)
        .run(&request, &ProgressReporter::to_channel(sender))
        .unwrap();

    let said: Vec<String> = events.try_iter().map(|event| event.message).collect();
    assert!(
        said.contains(&"The compiler is Clang 19.1.7, and the code is built as C++20.".to_owned()),
        "{said:?}"
    );
}

/// With a profile every DLL compile is given it - the stubs are not - and how it fitted is
/// counted from the compiler's own warnings and said.
#[test]
fn a_profile_goes_to_every_dll_compile_and_its_fit_is_said() {
    let fixture = fixture();
    let tools = FakeTools::new(good_dll());
    let mut request = request(&fixture, CppStandard::Cpp14, FortyThreeCivs::Disabled);
    request.profile = Some(fixture.root.join("vp64-abc123456.profdata"));
    fs::write(fixture.root.join("vp64-abc123456.profdata"), b"profile").unwrap();
    let (sender, events) = std::sync::mpsc::channel();

    Patch64Build::new(&fixture.toolchain, &tools)
        .run(&request, &ProgressReporter::to_channel(sender))
        .unwrap();

    let wanted = format!(
        "/clang:-fprofile-use={}",
        fixture.root.join("vp64-abc123456.profdata").display()
    );
    let calls = tools.calls();
    let dll_compiles: Vec<_> = calls
        .iter()
        .filter(|call| call.args.iter().any(|arg| arg.starts_with("/Yc") || arg.starts_with("/Yu")))
        .collect();
    assert!(dll_compiles.len() > 1);
    assert!(dll_compiles.iter().all(|call| call.args.contains(&wanted)));
    let stub = calls
        .iter()
        .find(|call| call.args.contains(&"/Z7".to_owned()))
        .unwrap();
    assert!(!stub.args.iter().any(|arg| arg.contains("fprofile")));
    // The marker naming the profile is compiled beside the version file and kept in the link.
    let marker = calls
        .iter()
        .find(|call| call.args.contains(&"vppgo.c".to_owned()))
        .unwrap();
    assert_eq!(marker.current_dir, build_dir(&fixture).join("dll/gen"));
    let marker_source = fs::read_to_string(build_dir(&fixture).join("dll/gen/vppgo.c")).unwrap();
    assert!(
        marker_source.contains(&format!(
            "VP-BUILD-PROFILE={} (installer)",
            crate::download::hash_file(&fixture.root.join("vp64-abc123456.profdata")).unwrap()
        )),
        "{marker_source}"
    );
    let response = fs::read_to_string(build_dir(&fixture).join("dll/link.rsp")).unwrap();
    assert!(response.contains("/INCLUDE:vp_build_profile\n"), "{response}");
    assert!(response.contains("\"gen/vppgo.obj\"\n"), "{response}");
    let said: Vec<String> = events.try_iter().map(|event| event.message).collect();
    assert!(
        said.iter()
            .any(|line| line == "The optimisation profile of the release fits every compiled function."),
        "{said:?}"
    );

    let fit = super::ProfileFit::of(&[
        "warning: a.cpp: function control flow change detected (hash mismatch) ?f@@YAXXZ Hash = 1 \
         up to 9 count discarded [-Wbackend-plugin]\nwarning: a.cpp: no profile data available \
         for function ?g@@YAXXZ Hash = 2 up to 0 count discarded"
            .to_owned(),
        "warning: b.cpp: Function control flow change detected (hash mismatch) ?h@@YAXXZ".to_owned(),
    ]);
    assert_eq!((fit.mismatched, fit.missing), (2, 1));
    assert!(fit.sentence().contains("does not fit 3 functions"), "{}", fit.sentence());
}

#[test]
fn a_dll_that_does_not_match_the_release_is_not_delivered() {
    let fixture = fixture();
    let tools = FakeTools::new(release_dll(
        &["DllGetGameContext"],
        &["?a@@YAXXZ", "?new@@YAXXZ"],
    ));
    let request = request(&fixture, CppStandard::Cpp14, FortyThreeCivs::Disabled);

    let error = Patch64Build::new(&fixture.toolchain, &tools)
        .run(&request, &ProgressReporter::silent())
        .unwrap_err();

    assert!(
        error.message().contains("does not match the DLL of the release"),
        "{}",
        error.message()
    );
    assert!(
        error.detail().contains("DllGetOutOfProcessInterfaceVersion"),
        "{}",
        error.detail()
    );
    assert!(error.detail().contains("?new@@YAXXZ"), "{}", error.detail());
    assert!(!request.output_path.exists());
}

#[test]
fn a_compile_failure_is_a_sentence_and_the_log_has_the_compiler_output() {
    let fixture = fixture();
    let mut tools = FakeTools::new(good_dll());
    tools.failing = Some("CvUnit.cpp");
    let request = request(&fixture, CppStandard::Cpp14, FortyThreeCivs::Disabled);

    let error = Patch64Build::new(&fixture.toolchain, &tools)
        .run(&request, &ProgressReporter::silent())
        .unwrap_err();

    assert_eq!(
        error.message(),
        "The 64-bit DLL did not compile. The full compiler output is saved in the build log."
    );
    assert!(
        error.detail().contains("CvUnit.cpp failed to compile"),
        "{}",
        error.detail()
    );
    let log = fs::read_to_string(build_dir(&fixture).join("build.log")).unwrap();
    assert!(log.contains("error: expected ';'"));
    assert!(
        !tools
            .calls()
            .iter()
            .any(|call| call.args.contains(&"@link.rsp".to_owned()))
    );
    assert!(!request.output_path.exists());
}

#[test]
fn a_source_that_is_not_the_locked_commit_is_refused_before_any_tool_runs() {
    let fixture = fixture();
    write(
        &fixture.root.join("source"),
        "CvGameCoreDLL_Expansion2/CvUnit.cpp",
        b"int edited;\n",
    );
    let tools = FakeTools::new(good_dll());
    let request = request(&fixture, CppStandard::Cpp14, FortyThreeCivs::Disabled);

    let error = Patch64Build::new(&fixture.toolchain, &tools)
        .run(&request, &ProgressReporter::silent())
        .unwrap_err();

    assert!(
        error.message().contains("does not match its release"),
        "{}",
        error.message()
    );
    assert!(tools.calls().is_empty());
}

#[test]
fn a_runtime_folder_without_the_release_dll_is_refused_before_any_tool_runs() {
    let fixture = fixture();
    fs::remove_file(fixture.root.join("VP64").join(RELEASE_DLL)).unwrap();
    let tools = FakeTools::new(good_dll());
    let request = request(&fixture, CppStandard::Cpp14, FortyThreeCivs::Disabled);

    let error = Patch64Build::new(&fixture.toolchain, &tools)
        .run(&request, &ProgressReporter::silent())
        .unwrap_err();

    assert!(
        error.message().contains("libraries of the 64-bit patch could not be read"),
        "{}",
        error.message()
    );
    assert!(tools.calls().is_empty());
}

#[test]
fn the_overlay_is_json_with_every_string_escaped() {
    let text = overlay_contents(
        &[PathBuf::from("/a \"b\"/src")],
        Path::new("/out/gen/commit_id.inc"),
    );
    assert!(text.contains(r#""name": "/a \"b\"/src""#), "{text}");
    assert!(
        text.contains(r#""external-contents": "/out/gen/commit_id.inc""#),
        "{text}"
    );
    assert!(text.starts_with("{\"version\": 0, \"case-sensitive\": \"false\""));
}
