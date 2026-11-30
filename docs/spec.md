# Spec - Civ 5 VP Installer

**Status:** ready-for-agent
**Vocabulary:** all capitalized terms are defined in `CONTEXT.md`. Decisions marked ADR-N are recorded in `docs/adr/`.

## Problem Statement

Installing Community Patch / Vox Populi today is painful in every scenario except "Windows user installing the latest release":

- The official installer covers **releases only**. Anyone who wants a development version of upstream `master` - which players frequently do - must clone a multi-gigabyte repository, compile a C++ DLL requiring Visual Studio 2008-era tooling or a Docker-based toolchain, and hand-copy folders per scattered manual-install notes.
- **Linux players** (running the Windows game under Proton) have no installer at all.
- **Mod developers** iterating on the DLL, SQL, or Lua have no quick path from "edited a file in my checkout" to "the game is running my change" - today that is a hand-rolled script on one developer's branch, requiring Docker and Python.
- Manual installs go stale: leftover files from previous versions cause corrupt installs, and the community's standing advice is "delete things by hand and clear the cache".

## Solution

A single-file executable - **Civ 5 VP Installer** - for Windows and Linux, styled as if it were part of Civilization V itself (the Vox Populi Civilopedia's Civ V look, Populi type - ADR-0003, with the game's own painting read from the player's installation - ADR-0012). The user picks a Version (Release, latest development, or any ref - or their own Local Repo), a Flavor (Community Patch only / Vox Populi / for a Modpack, neither), and toggles (EUI, 43 Civs). The installer fetches sources incrementally so nothing is downloaded twice, **compiles the DLL itself** with a bootstrapped, pinned clang toolchain wherever the selected sources do not already carry one built from them (no Visual Studio, no Docker, no Python on the user's machine), and deploys via Sync into the game's MODS, DLC, and Text Folders - deterministically, with stale files removed and everything outside the Claimed Folders untouched. Failed downloads or builds leave the existing installation intact. Uninstall restores an unmodded game.

## User Stories

1. As a player, I want to install the latest Vox Populi release with a few clicks, so that I can play without reading manual-install notes.
2. As a player, I want to install the latest development version of `master`, so that I can play with fixes and features not yet in a release.
3. As a player, I want to update an existing install to a newer version, so that staying current is a one-button action rather than a reinstall.
4. As a player, I want updates to download only what changed since my last install, so that updating is fast on a slow connection.
5. As an advanced player, I want to install an arbitrary branch, tag, or commit, so that I can test a specific fix a developer points me to.
6. As a player, I want to choose between Community Patch only and full Vox Populi, so that I get the experience I prefer.
7. As a Vox Populi player, I want an EUI option, so that I get the enhanced interface installed correctly (including the compatibility file swaps) without following instructions.
8. As a Community-Patch-only player, I want the EUI option to be unavailable, so that I cannot produce a broken install.
9. As a player, I want a 43 Civs option with either Flavor, so that I can play larger maps, with the correct DLL built and placed automatically.
10. As a player, I want Squads included automatically with Vox Populi, so that I get the standard experience without extra choices.
11. As a player, I want the installer to find my MODS, DLC, and Text Folders by itself, so that I never have to know where they are.
12. As a player whose game is somewhere unusual, I want to pick the folders manually with validation, so that a wrong folder is caught before anything is written.
13. As a Linux player running the game under Proton, I want detection to find the folders inside my Proton prefix and Steam library, so that installation works the same as on Windows.
14. As a Linux player with the native Aspyr port, I want the installer to tell me plainly that VP requires the Windows version under Proton and refuse to deploy, so that I don't end up with a silently broken game.
15. As a first-time user, I want the toolchain to download and set itself up automatically with visible progress, so that I never install Visual Studio, Docker, Python, or any compiler myself.
16. As a returning user, I want every install after the first to work offline-fast from the caches, so that reinstalling or switching configurations takes about a minute.
17. As a player, I want the DLL build skipped when the deployed DLL already matches what would be built, so that repeat installs are near-instant.
17a. As a player installing an official release, I want the DLL that release ships to be used as-is, so that my first install takes minutes rather than downloading gigabytes of build tools to reproduce a file that is already there.
17b. As an advanced user, I want to compile the DLL myself even for a release, so that I can check the shipped one against a local build.
18. As a player, I want a failed download or failed build to leave my current installation untouched, so that I can keep playing what I had.
19. As a non-programmer, I want build failures explained in plain language (with a suggestion to pick a Release), so that I'm not shown raw compiler output.
20. As a player, I want the full log saved to a file with copy/open buttons, so that I can report problems to developers usefully.
21. As a player, I want switching configurations (e.g. VP+EUI → CP-only) to remove exactly what no longer belongs, so that no stale files corrupt my game.
22. As a player with other mods installed, I want the installer to touch only its own Claimed Folders, so that my unrelated mods survive every operation.
23. As a player, I want the game's cache cleared automatically after each Deployment (with ModUserData preserved), so that I never hit the classic stale-cache corruption.
24. As a player, I want an Uninstall button, so that I can return to an unmodded game in one click.
25. As a player, I want to see where the installer stores its data and how large it is, and clear it with one button, so that I control the ~5 GB footprint.
26. As a player, I want my folder paths and last configuration remembered, so that updating later is a two-click affair.
27. As a player, I want to be notified when a newer installer exists, so that I can fetch it myself - without auto-update machinery running on my machine.
28. As a player, I want the installer to look and feel like Civilization V, so that it feels official and trustworthy rather than like a hacker tool.
29. As a mod developer, I want to point the installer at my Local Repo and have it build and deploy my working tree exactly as-is - uncommitted changes included, nothing in the checkout changed by the installer - so that my edit-to-game loop is fast. (git is only read, to name the DLL - ADR-0007.)
30. As a mod developer, I want the same Flavor/EUI/43-Civs options for my Local Repo as for GitHub versions, so that I can test any configuration of my changes.
31. As a mod developer, I want a Debug/Release choice in Dev mode, so that I can produce a debuggable DLL when I need one.
32. As a mod developer, I want to redeploy changed Lua/SQL while the game is running, so that I can hot-reload what the game permits; the installer must not block on a running game.
33. As a mod developer, I want the source file list read from the project file at the selected Version, so that builds don't break when upstream adds a source file.
34. As a Windows user on a locked-down machine, I want the installer to run as a lone exe without installation or admin rights, so that it works anywhere.
35. As a player who wants a faster script engine, I want to opt into LuaJIT, so that map generation and the interface are quicker - and I want my original game file put back when I uninstall.
36. As a player who uses other mods, I want to bake a Modpack of only my own mods from the MODS folder, with neither Community Patch nor Vox Populi, so that the Modpack's multiplayer-friendly packaging works for the rest of my mods too (ticket 15, ADR-0010).
37. As a player or developer installing a commit between Releases, I want each mod's `.modinfo` completed from its `.civ5proj` the way ModBuddy's Build would write it, so that I get what the commit's developers tested, without ModBuddy (ticket 17, ADR-0014).
38. As a player with other mods, I want a mod that lists a file it no longer has to be baked into my Modpack as the game would run it, so that a mod I play is not refused for a leftover line (ticket 18, ADR-0013).
39. As a mod developer installing my checkout, or a player baking a Modpack, I want to hear what the game's own database validation would find that the mods brought - a text reference nothing defines, a malformed tag, a unit without its 2D script - so that a typo is caught before a player sees a raw `TXT_KEY_` in the game (ticket 23, ADR-0017).
40. As a mod developer, I want to check my checkout without installing it - what the game's database validation would find, each finding pointed back into my files with the near name I probably meant, and each `.modinfo` against its `.civ5proj` - so that I can fix it before I push or release (ticket 24).
41. As a player, I want to tick the mods I play in the installer and start the game from it, with those mods ticked in the game's Mods menu even after an install or a cleared cache, so that I never tick the same mods again by hand (tickets 19, 20, 25, ADR-0019).
42. As a player who knows a phone better than a PC, I want one page with one obvious button - Install, Update, Apply changes or Play, whichever my game needs - and my own mods in one list, so that I never have to work out which part of the window does what (ADR-0020).
43. As a modpack maker, I want "As a modpack" on the first screen and the built pack's folder a click away, so that I can build a pack and zip it for others without hunting through options (ADR-0020).
44. As a player, I want what I tick or untick in the game's own Mods menu to be ticked or unticked in the installer too, while a cleared cache or the game's own rescans never erase my selection there, so that the installer is the safe copy of my mods (ADR-0021).
45. As a player, I want the 64-bit patch one click away on the card, the newest for my version, and never put in unasked while it is a beta, so that long games stop crashing out of memory and AI turns are faster without a second installer to run after every update (ADR-0022).
46. As a player, I want 32-bit to stay one click away, and the page to say plainly why a version or a choice cannot have the 64-bit patch, so that I am never left with a broken game or a silent downgrade (ADR-0022).
47. As a player, I want the 64-bit patch's own options on the page, read from and written to its options file, so that I can change them without editing an ini file (ADR-0022).

## Implementation Decisions

- **Application**: Rust + egui; one static binary per OS (Windows exe, Linux binary); no webview, no runtime dependencies beyond a desktop's standard graphics stack (ADR-0002). Name: "Civ 5 VP Installer". UI is English-only for v1.
- **Architecture / seams**: a **headless Core** is the single primary seam - it accepts an Install Configuration plus resolved folder paths, produces a plan, executes it, and reports progress/results. The egui layer is a thin shell over the Core. Inside the Core exactly two injected boundaries exist: the **source provider** (Upstream Cache / network) and the **toolchain runner** (compiler invocation). Everything else (detection, extraction, fingerprinting, Sync) lives behind the Core.
- **Sources**: two Installation Sources - the Upstream Cache (installer-managed, embedded-git incremental clone; blobless partial clone preferred, degrading to full clone if library support proves unreliable; nothing downloaded twice) and a Local Repo (used byte-for-byte as-is). Version tiers: Releases (`Release-*` tags), latest `master`, arbitrary ref.
- **DLL**: built locally, and never deployed from the repository except at a Release commit, where upstream refreshes the checked-in one in the Release commit itself (ADR-0001 and its Shipped-DLL correction). Which case applies is checked against the repository - the commit being installed must be the commit that last changed that DLL - so an Arbitrary Ref naming a Release qualifies, a Release that did not refresh its DLL does not - unless the DLL it carries is an earlier Release's and no game code changed since (ADR-0001's third correction) - and a Release with no DLL for the configuration is built rather than refused. "Compile the DLL myself" declines the Shipped one and is part of the Build Fingerprint. Everything below is about the build path, which every other Version still takes. clang-cl + lld with the settings proven in the docker-branch build (other clang configurations produce DLLs the game rejects) - that branch is `docker` on the **`Alpakinator/Community-Patch-DLL` fork**, not upstream, and the concrete URLs, checksum, ISO members, clang version and Linux fix-ups are recorded in `docs/pinned-artifacts.md`. Toolchain Bootstrap on first build: pinned portable LLVM plus Windows SDK 7.0 / VC9 CRT obtained from the pinned archive.org ISO and extracted **in-process** (UDF + MSI + CAB parsing inside the installer; no wine, msitools, or 7-Zip), with case-folding fixes applied on Linux. Build orchestration is ported into the installer - no Python. The source list comes from the DLL's project file at the selected Version (`CvGameCoreDLL_Expansion2/VoxPopuli.vcxproj` - earlier drafts said "`.civ5proj`", but those files are the mods' ModBuddy projects; the C++ sources are listed in the vcxproj). Compilation is incremental within a build; whole builds are skipped via the Build Fingerprint (input hash + deployed-DLL hash sidecar; both must match).
- **43 Civs**: DLL compiled with the 43-civ setting and placed in `(1)` as the only deployed DLL; `(3b)` receives only its `.modinfo` and `AdvancedSetup.lua`. The modinfo is the committed one; it still lists files `(3b)` no longer gets, which the game skips (ADR-0013), and Modinfo Completion adds nothing for files `(3b)` does not deploy.
- **Modpack**: an Install Mode beside the Mods install (tickets 11, 12): the selected mods and a full merge of the game's databases baked into the `VP_MODPACK` DLC. The player's own mods can be baked in on top of the Flavor's, or - with the **Own Mods Only** Flavor - alone, on the bare game: nothing is then fetched or built, and the pack runs the game's own DLL unless a ticked mod brings one. Own Mods Only is legal only as a Modpack, with at least one mod picked (ticket 15, ADR-0010). Only a mod the pack can carry whole is offered. A file, database update or entry point its modinfo lists but the mod lacks is no reason: the game skips those, and so does the pack, with a line in the log (ADR-0013). Most reasons are the mod's own; a hook into a UI or map-generation file, a mod's `<Dependencies>`, its `<Blocks>` in either direction and a game DLL of its own (one in the pack, and none beside the Community Patch) are judged against the whole selection - the managed mods plus the ticked ones, to a fixed point - live in the picker and again, by the same rule, before the build touches the game. Same-named `.lua`, `.xml` and `.sql` files across selected mods never refuse anything: they get a note under the ticked mod and a line in the log (ticket 16).
- **Modinfo Completion**: before Sync, each managed mod's `.modinfo` gains the actions, entry points and files its `.civ5proj` lists and it lacks, as ModBuddy's Build or upstream's `generate_modinfo.py` would write them, each placed after its `.civ5proj` neighbour. Add only: nothing committed is changed or dropped, nothing is added that this configuration does not deploy, and only the deployed copy is written, never a Local Repo. A modinfo lacking nothing deploys byte for byte, as every Release's does. The Modpack reads the completed copy. An unreadable `.civ5proj` deploys the committed modinfo and says so in the log (ticket 17, ADR-0014).
- **Dev mode**: a Local Repo's modinfo is checked against its folder. Files it lists that are missing get a line in the log, files present that it does not list a heads-up in the progress view, and neither stops the Deployment (ADR-0013).
- **Database Validation**: the Modpack merge runs the game's `ValidateGameDatabase` checks - foreign keys, tag format, unit 2D scripts - before its first update and after its last, and says what the mods added, in the game's words: in a Modpack Deployment for its pack, and in a Mods Deployment from a Local Repo by a merge run for the check alone. Never a refusal; with no base to merge onto, the check is skipped out loud (ticket 23, ADR-0017).
- **EUI**: legal only with Vox Populi. Deploys `UI_bc1` as DLC, swaps in `(3a)`, strips `LUA/` from `(1)` and `(2)`.
- **Old Versions**: every Release back to 1.0 installs as its own installer installed it. Which of upstream's three packagings a Version uses (its Source Layout) is settled by looking at the source. 2.0 to 4.8.1 keep the DLC folders under `Vox Populi Installer Files/` and deploy only the companions each Release had. 1.x is eight mods from ModBuddy project folders, with a `.modinfo` written for each that has none, and offers no 43 Civs. Every folder an old install leaves behind is a Claimed Folder (ADR-0016).
- **Deployment**: strict ordering fetch → build → Sync; failure at any stage aborts before the game is touched. Sync makes Claimed Folders exactly match the configuration (stale files deleted, unneeded Claimed Folders removed) and never touches anything else. Every Vox Populi configuration also deploys the tips XML to the Text Folder. Game `cache` cleared after each Deployment; `ModUserData` preserved. No running-game guard - deploying while the game runs is permitted deliberately. Uninstall removes all Claimed Folders and clears `cache`. When the LuaJIT engine is enabled, Sync also replaces `lua51_Win32.dll` in the Game Installation root, having first copied the original into the App Data Store; Uninstall restores it from that copy (ADR-0006). Silencing the main menu theme and playing the Vox Populi intro replace Brave New World's theme and opening movie on the same terms; these three Replaced Files are the only files outside the Claimed set that a Deployment writes.
- **Detection**: Windows - known-folder API for Documents, Steam registry + `libraryfolders.vdf` for the game. Linux - Steam library parsing plus the Proton prefix for the Documents side; the native Linux port is detected only to be refused with an explanation. Manual picker with validation as universal fallback.
- **Storage**: everything (Upstream Cache, Toolchain Cache, settings, logs) in the platform app-data location; the executable is a lone file. UI shows store location/size and offers a clear-data button.
- **Art**: the Vox Populi Civilopedia's Civ V look; no game asset shipped - the backdrop painting, corner fans and the emblem ring and glass are read from the player's own installation at runtime (ADR-0012); Populi embedded (ADR-0003, OFL).
- **Distribution**: own repository; CI-built binaries later; no auto-update - launch-time new-version notification only.

## Testing Decisions

- Tests exercise **external behavior only**, through the Core seam: given a fixture repository (a miniature Community-Patch-DLL layout) and temporary MODS/DLC/Text directories, run an Install Configuration and assert the resulting file tree. No test reaches into Core internals; the egui shell is not unit-tested.
- The two injected boundaries are faked: a fake source provider serving fixture trees, and a fake toolchain runner emitting a marker artifact as the "DLL". This keeps the suite free of the 1.45 GiB SDK download and multi-minute compiles.
- Behaviors covered through this one seam: the full Flavor/EUI/43-Civs deployment matrix (mirroring the official installer's file placement), Sync exactness and idempotence, removal of stale Claimed Folders on configuration switch, non-Claimed content preservation, cache clearing with ModUserData preservation, fingerprint-based build skipping (including the tampered-DLL case), abort-before-touch on fetch/build failure, Modinfo Completion (held byte for byte against the output of upstream's own `generate_modinfo.py`, kept as a fixture), and Uninstall.
- Real-toolchain and real-clone **integration tests** exist but run manually / on-demand, not per-commit.
- Prior art: none - greenfield repository; these tests establish the house style.
- **Platform verification constraint**: development and routine verification happen on EndeavourOS (Arch) only. Windows and other-distro verification is currently unavailable locally; it arrives later via CI runners (and, imperfectly, wine smoke-tests). Windows-specific code paths (registry, known folders, extraction) must therefore stay behind the tested Core seam with platform adapters as thin as possible.

## Out of Scope

- macOS support (the Mac port has its own DLL incompatibilities).
- The native Aspyr Linux port as a deployment target (detected, refused, explained - never supported).
- Auto-updating the installer itself.
- CI-built DLL artifacts as an install path (rejected in ADR-0001).
- Managing any mods outside the Claimed Folders; general mod-manager features. Baking a copy of the player's own mods into a Modpack only reads them (tickets 12, 15).
- Portable/exe-adjacent storage mode (explicitly reversed in favor of app-data).
- Installer UI localization.
- Windows/other-distro CI verification in v1 (constraint accepted; revisited when the repo gains CI).
- Replacing the game's SQLite, or making the game's EXE 64-bit: neither is possible. SQLite is statically linked with no exported C API, and the game ships only 32-bit executables (already `LARGE_ADDRESS_AWARE`). The 64-bit Patch runs the game DLL out of the EXE instead; it is installed, not built, here (ADR-0022).

## Further Notes

- Highest-risk technical bets, worth de-risking first: (1) blobless partial clone support in embeddable git libraries (fallbacks: full clone, or shipping a static git); (2) in-process ISO/MSI/CAB extraction fidelity against the real SDK ISO; (3) hand-crafted egui skin achieving genuine Civ5 fidelity.
- The official InnoSetup script and the docker-branch deploy script (`scripts/deploy_ingame.py` on the fork's `docker` branch) are the behavioral references for file placement; where they disagree with prose documentation, the InnoSetup script's placements win.
- The ~5 GB app-data footprint (git objects + working tree + toolchain) is a consequence of ADR-0001 and is surfaced honestly in the UI rather than hidden.
