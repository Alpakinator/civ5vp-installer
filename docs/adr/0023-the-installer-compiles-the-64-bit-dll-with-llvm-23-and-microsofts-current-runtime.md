# The installer compiles the 64-bit DLL with LLVM 23 and Microsoft's current runtime

"Compile the DLL myself" now works with the 64-bit patch: the installer builds the patch's x64
game DLL from the patch's own source, on Windows and on Linux, without Microsoft's compiler, and
puts it into the patch's pack in place of the release's. The owner asked for the newest LLVM and
the newest C++ the code allows, and for it to be tested in the game (2026-11-29).

## What the patch accepts

Nothing in the patch is signed. With `pack=1` the proxy checks three hashes, all in the pack's
`VP64` folder: the x64 DLL against `manifest.json` `x64_dll.sha256`, `purity.tsv` against
`manifest.json` `purity.sha256`, and `purity.tsv`'s own `dll_sha256` line, which names the DLL
it was derived for. The installer rewrites those three for the DLL it built, as the patch's own
packing tool does. The server's hard requirements are the exports
`DllGetOutOfProcessInterfaceVersion` (1) and `DllGetGameContext`, and imports from
`CvGameDatabase_x64.dll` within the list it was built with; the build is checked against the
release's own DLL for both before anything is staged (exports equal, database imports a subset).

The 32-bit fallback stays the release's Shipped DLL, whose hash `x86_dlls` already names: a
64-bit compile builds the 64-bit DLL only.

## The toolchain

The DLL and the patch's `server.exe` pass `std::string`, `std::vector` and `CvString` between
them, so the DLL must use the **MSVC 14.x STL and CRT, `/MD`** - the patch's 14.43.34808 - and not
the VC9 runtime of the 32-bit build. That runtime and the Windows SDK are plain files:

- **LLVM 23.1.6** (clang-cl, lld-link), llvm.org's portable `.tar.zst` for each host: 1.2 GB on
  Linux (glibc 2.34 or newer), 276 MB on Windows. `.tar.zst` over `.tar.xz` (2.0 GB, 0.9 GB):
  smaller and far faster to decode. The patch builds with LLVM 19.1.7; 23 is the newest.
- **MSVC 14.43.17.13 CRT and STL** (`Microsoft.VC.14.43.17.13.CRT.Headers.base` and
  `.CRT.x64.Store.base`, VSIX = zip: the `/MD` import libraries are in the Store package, not
  `x64.Desktop.base`, which holds only the static runtime) and **Windows SDK 10.0.26100** (its
  `um` and `shared` headers and x64 libraries, and the UCRT from the manifest's own
  `Microsoft.Windows.UniversalCRT.HeadersLibsSources.Msi`; MSI + only the cabinets that hold
  them), pinned file by file - URL and SHA-256 - from Visual Studio's release-channel manifest,
  the way `xwin` reads it. 109.5 MB: measured from every system header a C++14 and a C++23
  compile open and every library the link takes (`winrt` and `cppwinrt` are never opened). Microsoft's licence terms apply to these
  files; the installer names them where the player chooses the compile.
- The three runtime libraries the DLL links against - `CvGameDatabase_x64`,
  `CvLocalization_x64`, `lua51_x64` - are not rebuilt: their import libraries are made from the
  shipped DLLs' export tables. The closed libraries' stubs (FireWorks, CvGameCoreDLLUtil,
  CvWorldBuilderMap, FLua, lua51) are compiled from the patch's `closedlib-stubs`.

No Microsoft compiler, no Visual Studio, no Wine.

## The recipe

Transcribed from the patch's `64bit/tools/x64-dll/build.py --config release` and
`closedlib-stubs/build_stubs.py`, as `release` - not `release-pgo`, whose profile the patch does
not publish (about 13-15% slower per turn, by the patch's own measurement). Four deviations, all
needed off Windows or by LLVM 23:

- the runtime and SDK directories with `/imsvc` (vcvars does not exist off Windows);
- `-fms-compatibility-version=19.43.34808` (clang-cl reads it from `cl.exe` on Windows only);
- `-Xclang -init-datetime-macros=default`: LLVM 23's `/Brepro` makes `__DATE__` and `__TIME__`
  read `"1"`, where LLVM 19 took them from `SOURCE_DATE_EPOCH`;
- a case alias for `<MMSystem.h>` on case-sensitive file systems.

**The C++ standard.** C++14 is the patch's, and the default. The newer standards do not compile
with the standard alone - `std::tr1` is gone and `std::byte` collides with Windows' `byte` from
C++17, and from C++20 clang-cl drops delayed template parsing - but they do with four switches
that keep the old code's meaning: `/D_HAS_TR1_NAMESPACE=1 /D_HAS_STD_BYTE=0 /Zc:twoPhase-
/D_ENFORCE_MATCHING_ALLOCATORS=0` (the last for a map in `CvInfos.cpp` whose allocator type is
wrong). C++20 and C++23 are offered in Dev mode. With every newer check switched off they compile
the same code; nothing in the game gains until the code itself is moved on.

## Evidence (2026-11-29, 0.1b5h2, Release-5.5)

- **Built on Linux**, LLVM 23.1.5, full LTO: 178 files, no errors; exports equal to the release's
  DLL; the same 45 imports from `CvGameDatabase_x64`. Compile 2 minutes on 4 jobs, link 4-7
  minutes single-threaded at 7 GB.
- **Identical games.** The headless host (`civ5-headless`, `bin-msvc14`) played the same seeded
  game 30 turns with the release's DLL and with the C++14, C++20 and C++23 builds: the final
  state, the replay and every game message are byte-identical across all four.
- **In the game**, Proton 11, through the patch's `server.exe`: 20 turns of Vox Populi with each
  of the three, no assert, no Lua error, no patch report.

## Consequences

- A second toolchain beside the 32-bit one (LLVM 18.1.8 and the Windows SDK 7.0 ISO): a player
  who compiles both downloads both. Moving the 32-bit build to LLVM 23 is a separate decision.
- The patch's source comes from its fork (`artemigkh/Community-Patch-DLL`) at the commit the
  release names, fetched into the Upstream Cache, where it shares Vox Populi's objects and costs
  only its own changes; the folders the build reads are written out beside it.
- Speed: without the patch's profile the local DLL is slower than the release's. Training a
  profile of our own on the headless host is the next step; until it is measured, the release's
  DLL stays the default and the compile is a choice.
