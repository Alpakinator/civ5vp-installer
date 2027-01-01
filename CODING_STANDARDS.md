# Coding Standards - Vox Populi Launcher

The invariants that make this project's architecture hold. Each one traces to `docs/spec.md` or an ADR; the trace is given so a reviewer can check the rule against its source rather than take it on faith.

`/code-review`'s **Standards** axis reads this file. Violations are review findings, not style nits.

> **Status:** in force; `scripts/check.sh` enforces part of it. When a rule no longer fits, amend this file rather than quietly working around it.

## Architecture

**1. The Core is headless and knows nothing about egui - enforced by the crate boundary.**
The Core is its own library crate with no dependencies, and only the egui shell may reach a UI crate; `crates/standards/tests/dependencies.rs` fails otherwise. If a Core type seems to need a colour or a rectangle, the design is wrong.
_Spec: "a headless Core is the single primary seam… the egui layer is a thin shell over the Core."_

**2. The Core has exactly three injected boundaries: the source provider, the toolchain runner, and the modpack assembler.**
These are traits, injected at construction. Everything else - detection, extraction, fingerprinting, Sync - is concrete behind the Core. A fourth public trait in the Core fails `crates/standards/tests/sources.rs`. The modpack assembler is the Core's SQLite boundary, so it also reads and writes the Launch ticks in the game's mods database (ticket 25); that is a second job for the same machinery, not a fourth boundary.
_Spec: "Inside the Core exactly two injected boundaries exist." Amended by ticket 11: the Modpack's database merge needs a SQLite engine, which rule 1's zero-dependency Core cannot hold, and which tests must be able to fake - the same reasons the toolchain runner is a boundary. The seam is deliberately narrow: the Core stages every Modpack file itself; only "apply these update files to copies of these two databases and dump them" crosses._

**3. The egui shell contains no logic beyond calling the Core and rendering what it returns.**
No domain decisions in the UI layer: not which folders are Claimed, not whether EUI is legal with the chosen Flavor, not what order things happen in. The shell may own pure presentation state (which panel is open, scroll position). If a rule could be tested, it belongs in the Core.
_Spec + ticket 01: "the egui shell contains no logic beyond calling the Core."_

**4. Platform-specific code lives in thin adapters at the edge.**
`#[cfg(windows)]` / `#[cfg(unix)]` appears only in adapter modules (path detection, known folders, registry, case-folding); in the Core that is `detect/platform.rs`, held by `crates/standards/tests/sources.rs`. The thinner the adapter, the less untested Windows code exists.
_Spec: "development and routine verification happen on EndeavourOS (Arch) only… Windows-specific code paths must stay behind the tested Core seam with platform adapters as thin as possible."_

**5. No external process except what the installer itself brings.**
Assume the user's machine has **nothing**: no git, no Python, no Docker, no wine, no 7-Zip, no msitools, no compiler, no Rust. The executable is a lone file that works on a fresh machine with no admin rights (user story 34). ISO/MSI/CAB extraction and build orchestration happen in-process. `Command::new` is a clippy error (`clippy.toml`) except at the three permitted exceptions, which carry an `#[expect]`: invoking the bootstrapped clang/lld from the Toolchain Cache (through the toolchain-runner boundary), and the desktop's own file opener (`explorer`/`open`/`xdg-open`) behind the "Open log" and "Open" buttons and Launch's `steam://` link - best-effort, present on any machine with a desktop, and never on the install path (user story 20 asks for the button; a failure to open costs nothing but the click). The third is the game itself, started at the player's Play by the Core's plan (ADR-0043): the game's EXE on Windows, Steam's own command for it through `sh` on Linux.
_ADR-0001; spec: "no Visual Studio, no Docker, no Python on the user's machine… UDF + MSI + CAB parsing inside the installer."_

Git is `gix`, embedded, one shallow fetch per Version (ADR-0004). History: the spec left this open; the preference was an embedded library doing a blobless partial clone, but the spec names "shipping a static git" as an accepted fallback if library support proves unreliable. If that fallback is taken, the binary the installer executes must be one it ships or bootstraps itself - never the user's `git` - and the decision needs an ADR.
_Spec, Further Notes: "blobless partial clone support in embeddable git libraries (fallbacks: full clone, or shipping a static git)."_

## Safety of the user's game

**6. Nothing outside the Claimed Folders and Claimed Files is ever written, moved, or deleted.**
Every path the installer writes to must be derived from a Claimed Folder root or be a Claimed File. Code that constructs a destination path any other way is a defect regardless of what it does. The game's `cache` folder is the one additional path the installer may clear, and the mods database inside it, `cache/Civ5ModsDatabase.db`, one of the few files outside them it may write: the ticks Launch writes, and the order of the ticked rows, put right at start and when the game closes, never while the game runs (ADR-0019). The others are the 64-bit patch's Switch Files in the Documents Folder - `config.ini` (only the patch's `[DisableSystems]` keys), `VP64Options.ini`, `GraphicsSettingsDX11.ini` (only the numbers the patch holds down: `Terrain64Chunks`, or those its release names) and the three side files - written only by the patch's switch and its options, never while the game runs (ADR-0022), except an option of a release that takes them in the running game (ADR-0050). On Linux, Proton Setup writes the game's launch options in Steam's `localconfig.vdf` (only while Steam is closed) and `msimg32.dll` in the Game Installation, only when the player presses its button (ADR-0024). Play writes `steam_appid.txt` beside the game's EXE when it starts the game directly (ADR-0043). In the MODS Folder, at the player's click only: the Catalogue's downloads (ADR-0028), a `.modinfo` whose parts are left out (ADR-0029), and, on Linux, a removed mod's folder, moved to the system's trash - never deleted (ADR-0031). `ModUserData` is never touched.

Both sets are closed and both live in `CONTEXT.md`; `crates/standards/tests/claimed.rs` fails when the code claims a name `CONTEXT.md` does not list. Claimed Files exist because the Text Folder belongs to the game - the installer deploys two files into it and cannot replace the folder wholesale the way it does its own.

_Spec: "never touches anything else"; user stories 22, 23. `CONTEXT.md`'s Text Folder entry - "Receives `VPUI_tips_en_us.xml`… The third deployment target alongside the MODS and DLC Folders."_

**7. Strict ordering: fetch → build → Sync. Failure before Sync leaves the game untouched.**
No partial deployment. Nothing may be written into a Claimed Folder until the fetch and the build have both fully succeeded.
_Spec: "failure at any stage aborts before the game is touched"; user story 18._

**8. Sync is deterministic and idempotent.**
Running the same Install Configuration twice produces the same tree and the second run changes nothing. Same input, same Build Fingerprint, byte for byte. `HashMap`/`HashSet`, whose order is random, are clippy errors (`clippy.toml`).
_Spec: "deterministically, with stale files removed"; Build Fingerprint definition in `CONTEXT.md`._

## Errors and logging

**9. No `unwrap`, `expect`, panic, or `unreachable!` on any path reachable from the UI.**
Denied at every crate root; tests and `main()`'s startup wiring are exempt.

**10. Every user-facing error carries a plain-language message.**
Raw compiler output, git errors, and IO errors go to the log file; the UI gets a sentence a non-programmer can act on. Build failures suggest picking a Release.
_User stories 19, 20._

**11. Anything a user might report goes to the log file.**
The log is the support channel - full detail, stable line shapes, no swallowed errors.

## Tests

**12. Tests exercise external behavior through the Core seam only.**
Given a fixture repository and temporary MODS/DLC/Text directories, run an Install Configuration and assert the resulting file tree. No test reaches into Core internals, asserts on private structs, or exists only to pin an implementation detail. Items are not made `pub` for testing. Because the Core is a separate crate (rule 1), integration tests under `tests/` can only see its public API - the boundary is enforced, not merely agreed.
_Spec: "No test reaches into Core internals; the egui shell is not unit-tested."_

**13. The source and toolchain boundaries are faked in the fast suite.**
A fake source provider serves fixture trees; a fake toolchain runner emits a marker artifact as the Built DLL. The per-commit suite never downloads the 1.45 GiB SDK image and never invokes a real compiler.
_Spec: "This keeps the suite free of the 1.45 GiB SDK download and multi-minute compiles."_

**14. Real-toolchain and real-clone integration tests are `#[ignore]`d, not deleted.**
They run on demand; `crates/standards/tests/sources.rs` fails on a `real_*.rs` test without `#[ignore]`. "The tests pass" means the fast suite passed - say so explicitly, and never claim the real toolchain path works on the strength of fakes alone.
_Spec: "Real-toolchain and real-clone integration tests exist but run manually / on-demand."_

**15. UI work is verified by rendering, not by assertion of intent.**
Screens are covered by `egui_kittest` snapshot tests (AccessKit tree for behavior, rendered PNG for looks). "It should look right" is not a verification; a committed snapshot is. Snapshot baselines are reviewed before they are committed - an updated baseline that nobody looked at proves nothing.

## Vocabulary and dependencies

**16. Domain types and test names use `CONTEXT.md` terms exactly.**
`InstallConfiguration`, `ClaimedFolder`, `Sync`, `Deployment`, `BuiltDll`, `BuildFingerprint`, `UpstreamCache`, `ToolchainCache`, `LocalRepo`, `Flavor`, `Version`. Not synonyms, not abbreviations invented on the spot.

**17. Every new dependency needs a reason.**
The deliverable is one static binary per OS with no runtime dependencies beyond the desktop graphics stack. Prefer pure-Rust crates; be suspicious of anything pulling a C toolchain, and note the justification in the commit that adds it.
_ADR-0002._

**18. `unsafe` only in platform adapters, only with a safety comment.**
Denied at every crate root; an adapter opts in with `#[expect(unsafe_code)]` and a `// SAFETY:` comment per block.

## Which of these are permanent, and which expire

Two different kinds of rule are mixed above, and they age differently.

**Project decisions (1-8, 10, 12-14, 16).** These encode choices about *this* installer that no model can infer: the shape of the seam, what Sync may touch, why Windows code hides behind an adapter, what "tested" means here. They are specification. They do not expire with model generations and they stay whether or not any agent would have got there alone. Their reader is `/code-review`, which needs a citable rule to turn a judgment call into a finding.

**Behaviour corrections (11, 17; 9 and 18 are lints now).** These are general engineering hygiene - don't `unwrap`, log enough to debug, justify dependencies, comment your `unsafe`. A capable model may well do all of this unprompted, in which case the rule is costing attention and buying nothing.

Treat the second group as **ablation candidates**. Once there is real code, the honest test is Anthropic's own: remove them, work normally, and watch whether the behaviour actually degrades. Add back only what gets violated repeatedly. Predicting which instructions a model needs is guesswork; observing which it ignores is not.

Re-run that check when a new model ships. The first group stays put.
