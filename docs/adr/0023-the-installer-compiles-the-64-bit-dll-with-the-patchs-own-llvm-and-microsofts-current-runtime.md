# The installer compiles the 64-bit DLL with the patch's own LLVM and Microsoft's current runtime

"Compile the DLL myself" now works with the 64-bit patch: the installer builds the patch's x64
game DLL from the patch's own source, on Windows and on Linux, without Microsoft's compiler, and
puts it into the patch's pack in place of the release's. The owner asked for the newest LLVM and
the newest C++ the code allows, and for it to be tested in the game (2026-11-29); a day later,
once the patch published the profile its DLL is tuned with, for the patch's own compiler
instead, so that a DLL compiled here is as good as the release's (2026-11-30). The compiler is
now the patch's, LLVM 19.1.7; what LLVM 23 was is kept below where it explains the choice.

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

- **LLVM 19.1.7** (clang-cl, lld-link), "exactly" as the patch's `64bit/BUILDING.md` asks:
  llvm.org's release for each host, a `.tar.xz` of 1.65 GB on Linux (glibc 2.34 or newer) and
  0.85 GB on Windows. It costs more than LLVM 23.1.6 did (1.2 GB and 276 MB as `.tar.zst`, which
  19.1.7 does not come as) and unpacks in minutes where that took 43 seconds; the profile is
  what it buys (below). On Linux its linker will not start without a `libxml2.so.2`, which
  distributions with libxml2 2.14 or newer no longer have and which it calls only to merge
  manifest files - never in this link. As with the 32-bit compiler's `libtinfo.so.5`
  (ADR-0005) the llvm.org build is kept and the missing library goes beside it; here it is a
  1.3 KB stand-in the installer writes itself, the sixteen names the linker imports and no
  code, because distributions build the real library against ICU, which would have to come
  too (`docs/pinned-artifacts.md` §9).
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

Transcribed from the patch's `64bit/tools/x64-dll/build.py` and
`closedlib-stubs/build_stubs.py`: `--config release-pgo` where the release publishes its profile
for the source being compiled, `--config release` where it does not. Three deviations, all
needed off Windows:

- the runtime and SDK directories with `/imsvc` (vcvars does not exist off Windows);
- `-fms-compatibility-version=19.43.34808` (clang-cl reads it from `cl.exe` on Windows only);
- a case alias for `<MMSystem.h>` on case-sensitive file systems.

## The profile, and why the compiler is the patch's

From 0.1b5h2 a release carries `vp64-<commit>.profdata` beside its installer and names its
SHA-256 in `SHA256SUMS.txt`: what the patch's training games ran most, which
`/clang:-fprofile-use=` has the compiler lay the DLL out by. The patch measures a DLL without it
13-15% slower a turn. The installer downloads it into the patch's cache folder, checks it
against the release's checksum, and compiles with it - when its name carries the commit being
compiled and a checksum vouches for it; otherwise without, saying so. Its hash is part of the
compiled DLL's cache key.

A profile is keyed by a hash of each function's control flow **as the compiler that trained it
saw it**. LLVM 23.1.6 with 0.1b5h2's profile (2026-11-30): the DLL builds and passes every
check, but the compiler discards the profile for 1,411 functions whose hash no longer matches
and has none for 485 - `CvPlayerAI::getPlayer`, the most-run function of all, and the path
finder's core (`CvAStar::CreateChildren`, `PathValid`, `PathCost`, `UpdateNodeCacheData`,
`CvUnitMovement::GetCostsForMove`, `CvUnit::canEnterTerrain`) among them; 41 of the discarded
ran over 100 million times in training. The patch's own rule is to retrain above 1% unmatched.
LLVM 19.1.7 with the same profile: no function's hash differs, and 407 are functions the
profile has no record of. So the compiler follows the patch, and moves when the patch's does.

`-mllvm -pgo-warn-missing-function` makes the compiler name every function the profile does not
fit; the build counts them and says the number in the progress and the build log.

`release-pgo` also links in a 96-byte data section, `.vppgo`, naming the profile's SHA-256
(`VP-BUILD-PROFILE=<hash>`), which the patch's tools read to tell which profile a DLL was built
from. The installer's DLL carries the same section; the note after the hash says `(installer)`
where the patch's says `(tools/x64-dll/build.py --profile)`.

**The C++ standard.** C++14 is the patch's, and the default. The newer standards do not compile
with the standard alone - `std::tr1` is gone and `std::byte` collides with Windows' `byte` from
C++17, and from C++20 clang-cl drops delayed template parsing - but they do with four switches
that keep the old code's meaning: `/D_HAS_TR1_NAMESPACE=1 /D_HAS_STD_BYTE=0 /Zc:twoPhase-
/D_ENFORCE_MATCHING_ALLOCATORS=0` (the last for a map in `CvInfos.cpp` whose allocator type is
wrong). C++20 and C++23 are offered in Dev mode. With every newer check switched off they compile
the same code; nothing in the game gains until the code itself is moved on.

## Evidence (2026-11-29, 0.1b5h2, Release-5.5, LLVM 23)

- **Built on Linux**, LLVM 23.1.5, full LTO: 178 files, no errors; exports equal to the release's
  DLL; the same 45 imports from `CvGameDatabase_x64`. Compile 2 minutes on 4 jobs, link 4-7
  minutes single-threaded at 7 GB.
- **Identical games.** The headless host (`civ5-headless`, `bin-msvc14`) played the same seeded
  game 30 turns with the release's DLL and with the C++14, C++20 and C++23 builds: the final
  state, the replay and every game message are byte-identical across all four.
- **In the game**, Proton 11, through the patch's `server.exe`: 20 turns of Vox Populi with each
  of the three, no assert, no Lua error, no patch report.

## Evidence (2026-11-30, 0.1b5h2, Release-5.5, LLVM 19.1.7 and the release's profile)

- **Built on Linux** through the installer's own bootstrap and build: 178 files, no errors;
  exports equal to the release's DLL, its database imports all among the release's. The profile fits every
  function it has a record of (0 changed, 407 unknown to it). The DLL has the release's
  sections, `.vppgo` among them, and its code is 16,042,454 bytes against the release's
  16,019,318 (LLVM 23 with the profile: 15,172,294; without: 13,600,246). Two builds in a row
  have byte-identical code. 9 to 17 minutes on a machine busy with other work.
- **Identical games.** The headless host played the same seeded Standard game 150 turns with
  the release's DLL, this build, LLVM 23 with the profile and LLVM 23 without: the final state,
  the replay and every game message are byte-identical across all four, in all eight games.
- **Speed**, CPU seconds of the host for those 150 turns, the games taken in turn on a machine
  running eight other games at once (so a game varies by a fifth from one run to the next):

  | DLL | runs | CPU seconds |
  | --- | --- | --- |
  | the release's | 3 | 47.8, 49.5, 60.4 |
  | compiled here, LLVM 19.1.7 with the profile | 3 | 38.3, 45.9, 47.3 |
  | compiled here, LLVM 23.1.6 with the profile | 1 | 43.9 |
  | compiled here, LLVM 23.1.6 without (what the installer built before) | 1 | 75.8 |

  The profile is what counts: a DLL compiled with it is as fast as the release's, and one
  without takes half as long again. Between LLVM 19 and LLVM 23 with the profile this
  measurement shows nothing - the runs overlap. LLVM 19 is chosen for the fit, which is counted,
  not for a speed that was measured.
- **Not run in the game itself** with this build: the 20 turns under Proton above were LLVM 23's.

## Consequences

- A second toolchain beside the 32-bit one (LLVM 18.1.8 and the Windows SDK 7.0 ISO): a player
  who compiles both downloads both. The 32-bit build stays where it is: nobody publishes a
  profile for it, so a compiler change would buy it nothing.
- The patch's source comes from its fork (`artemigkh/Community-Patch-DLL`) at the commit the
  release names, fetched into the Upstream Cache, where it shares Vox Populi's objects and costs
  only its own changes; the folders the build reads are written out beside it.
- The compiler is pinned to the patch's. When the patch moves to a newer LLVM, its profiles
  move with it and this pin has to follow, or every function's profile is at risk again; the
  count the build prints is how that shows.
- A release without a profile (before 0.1b5h2) compiles as `release`, and is that much slower
  than its own shipped DLL.
- The build tools are looked for in two places, in this order (2026-12-01). First the
  release's own tag: 0.1b5h2's held the folder `64bit/`, and the patch's author means to cut
  every later release from the main branch of his repository, each tag holding all of it.
  Then the tag the release's manifest leads to: `built.tools_commit` is a commit of the patch's
  own repository, which is not public, and the patch exports its folder `64bit/` into the fork
  under `export/x64-<the commit's first seven digits>`. 0.1b5h3's own tag is the fork commit and
  nothing more, so its tools are only there (`export/x64-76216dd`, pushed a day after the
  release, once asked for). 0.1b6, the first release cut from that main branch, holds them at
  its own tag again. A place counts when it holds every file and its lock vouches for
  the source; with none, the refusal is the last place's, naming its tag.
- A DLL that cannot be compiled does not cost the player the install (owner, 2026-11-30): the
  source or build tools not published (0.1b5h3's were not, at its release), the tools not
  downloaded, a failed compile - the pack's own DLL, the release's, goes in, and the reason is
  a heads-up that outlasts the run.
