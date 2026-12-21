# A failing file is loaded as the game loads it

A mod that loads through the Mods menu could not go into a pack. A probe mod with one failing
statement, ticked beside Vox Populi, loaded in the game, and the launcher refused it: "The
modpack could not be built. probe.sql in the mod "Err Probe (v 1)" failed: a table it needs is
not there. Remove or update that mod, then try again." The merge stopped at the first failure
of any file (`file_error` in `crates/modpack/src/apply.rs`), and the owner wants the launcher
to do what the game does.

## Measured in the game (2026-12-21)

Vox Populi 5.5.1 in a modpack, the probe mod "Err Probe" ticked in the Mods menu, the cache
cleared, each value read in the game with `GameInfo.Defines`:

- **`probe.sql`** inserts `PROBE_SQL_A` into `Defines`, then inserts into `NoSuchTableAtAll`,
  then inserts `PROBE_SQL_C`. `PROBE_SQL_A` is there and `PROBE_SQL_C` is not. The game runs
  an `.sql` up to its first failing statement, keeps what ran before it, and skips the rest of
  the file.
- **`probe.xml`** has a `Defines` row `PROBE_XML_A`, then a row named `MAX_CITY_HIT_POINTS`,
  which is there already (its `UNIQUE` fails), then `PROBE_XML_C`. None of the three is there,
  and `MAX_CITY_HIT_POINTS` is still 250. The game takes a failing `.xml` back whole.
- **`probe2.xml`** has a `Defines` row `PROBE_XML2_A`, an `<Update>` of it, a table
  `NoSuchXmlTable`, then a row `PROBE_XML2_C`. Neither row is there: taken back whole.
- The game went on with the next file (`probe2.xml` after `probe.xml` failed), and with the
  game. `Database.log` has "no such table: NoSuchTableAtAll", "In XMLSerializer while updating
  table Defines from file probe.xml." and "In XMLSerializer while updating table NoSuchXmlTable
  from file probe2.xml."

The merge was wrong the other way too. Since ticket 11 it skipped a `<Row>` that is already
there and kept the rest of the file, on the guess that "the game does not abort a whole
activation over a duplicate row". `probe.xml` shows the game takes the whole file back.

## The decision

- **An `.sql` runs up to its first failing statement.** Its statements run in the transaction
  the files share. SQLite takes back the failing statement alone, so what ran before it stays,
  and the rest of the file is not run. The queued `ALTER TABLE ... ADD` and `RENAME`
  (`PendingAlters`) take only statements SQLite would run as they are: a duplicate column, a
  missing table or a rename SQLite would refuse runs at once and fails at its own place in the
  file. A queued column is kept like any other statement before the failure. A file that opens
  its own transaction and fails inside it leaves that transaction open. The files after it go
  on in it, and the last commit ends it, as for what any `.sql` ran. A statement that rolls
  back the whole transaction - one meeting a table declared `ON CONFLICT ROLLBACK`, or a
  trigger that raises `ROLLBACK` - stops the build: it takes back the files before it as well,
  and the pack could not be what the game builds.
- **An `.xml` that fails anywhere is taken back whole**, through a `SAVEPOINT` per file. That
  covers a row that is already there (no longer skipped row by row), a table that is not there,
  an element the merge does not know, a root other than `<GameData>`, and XML that does not
  parse. Queued schema edits that the file touches are written before its savepoint, so taking
  the file back does not take them back too. The watch that says whose rows are whose
  (ADR-0034, and the amendment of ADR-0017) forgets what it saw the file do, and the id
  triggers it put on tables for it. A row added later in the same place is not put down to the
  mod of the file taken back.
- **Then the next file and the next mod**, of the player or of what the launcher installs.
- **Each failure is said where the result is**, as the findings of the check are. The merge
  hands back a `FailedUpdate` for each file, with its owner, whether what ran before stays, and
  the reason in a player's words. The Core makes one sentence of each: the file, whose it is,
  the reason, and "The game skips the rest of that file, and so does the pack" (an `.sql`), or
  "The game leaves out the whole file, and so does the pack" (an `.xml`). It goes to the log,
  and to a red notice under the result line, above the findings of the check, since a file
  that stopped part way explains some of them. The data check of a Mods Deployment
  (`run_data_check`) runs the same merge, so it takes failing files the same way and says them
  the same way. Check of a Local Repo lists them and no longer calls such a checkout clean.
  Before, a failing file only made the check say it was skipped.

### The files of what the launcher installs

A failing file of the Community Patch, Vox Populi or EUI was refused with `FRESH_BASE_STEPS`.
The steps take a new copy of the game data the pack is built on (`modpack-base`). The copy is
taken once and never checked again (ADR-0011), and a copy that holds part of a mod makes the
files of Vox Populi fail: `WorkerPlanner.sql` did for a player on 1.0.0 (2026-12-02).

What such a failure means, measured: the 423 files of Vox Populi 5.5.1 (the Community Patch,
Vox Populi, the EUI files and Squads), merged onto the copy on this machine with the map packs
left out as a pack leaves them, have no failure, and no row skipped as a duplicate either
(`crates/modpack/tests/real_merge.rs`). So a file of a published Version that fails means one of
three things: the copy is not clean, the merge is not the one the game makes, or the files fail
in the game too (a Local Repo, or a Release with a broken file). Only the first makes the pack
differ from what the game builds, and only there did the refusal help. In the third it made a
pack impossible that the game plays.

- **The refusal moves to the copy itself.** At every merge from the start, before the first
  file, the copy is held again to the first rule of ADR-0011: no `CustomModOptions`, a table of
  the Community Patch. That rule needs nothing beside the file, so it can be held on a stored
  copy. Rules 2 and 3 need the mods database of the session that wrote it, which a stored copy
  does not have. A copy that holds the Community Patch is the pollution that breaks the most:
  it holds the rows the files of the Community Patch add, from `CommunityTables.xml` on, so
  they fail on it. It is refused with the step on the page ("Press 'Clear stored data' under
  'More options', 'Storage', then try again") and `FRESH_BASE_STEPS` on hover. A merge that
  starts from the kept data of the installed mods starts from a copy held to it already.
- **Otherwise a file of the installed mods is loaded as the game loads it**, like one of the
  player. Its sentence names the folder it is in ("(1) Community Patch") and says that it is not
  from a mod the player ticked. Then it gives the step in visible text, since a copy that is not
  clean is the usual cause: "Press 'Clear stored data' under 'More options', 'Storage', then
  build the modpack again. If the file fails again, it fails in the game too." A copy taken anew
  is held to all the rules of ADR-0011, so a failure that comes back is in the files themselves.
- **The data of the installed mods is not kept** (`modpack-kept`) when one of their files
  failed: a build that starts from it would not say so. The next build merges them again and
  says it again.

## Checked

- The fast suite holds each measured case on miniature schemas
  (`crates/modpack/tests/assembler.rs`, "a file that fails"): the `.sql`, both `.xml` files, a
  table an `.xml` taken back declares, a file failing inside its own transaction, columns added
  before a failure, the copy holding the Community Patch, and a failing installed file said by
  every build. The watch is held in "whose a broken row is": the rows and the id triggers of a
  file taken back. The sentences of the Core are held in `crates/core/tests/modpack.rs`,
  `data_check.rs` and `repo_check.rs`.
- On real data, before and after this change, with the map packs left out: Vox Populi 5.5.1
  alone (423 files) and with the ten other mods of the modpack on this machine (431 files) dump
  the same bytes, and the merge takes as long (2.0 to 2.6 s in a debug build either way, run
  one after the other, the savepoints included).
- The three probe files after Vox Populi 5.5.1 on the copy on this machine, through
  `real_merge.rs`: the merge says the three failed, and its `Defines` hold what the game held -
  `PROBE_SQL_A` and none of the other five, `MAX_CITY_HIT_POINTS` 250.

## Consequences

- A mod that loads through the Mods menu goes into a pack, loaded as far as the game loads it.
- A pack with a mod whose `.xml` adds a row that is already there no longer holds the rest of
  the rows of that file. The code of such a pack differs from one built by 2.1.9, so players
  building it together need the same launcher.
- What the game does was measured with these three failures. These are assumed, not measured:
  that an element the merge does not know, a root other than `<GameData>`, and XML that does
  not parse fail their file as a failing row does; that a file opening its own transaction
  behaves in the game as here; and a `<Table>` of a table that is there already, which the
  merge creates `IF NOT EXISTS`, as before.
- A queued column whose definition SQLite cannot read fails when the queue is written, not at
  its own statement, and stops the build as before. No mod seen here has one.
