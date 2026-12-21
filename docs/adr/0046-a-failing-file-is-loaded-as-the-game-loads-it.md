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

## Measured in the loader of the game (2026-12-21)

civ5-headless 0.4.1 (`/data/chest/civ5-headless`, `civ5headless.exe builddb` under wine) runs the
loader of the game itself: `Database::XMLSerializer::Load` for an `.xml` and
`Database::Connection::ExecuteMultiple` for an `.sql`, from `CvGameDatabaseWin32Final
Release.dll`. Its `kit/docs/database-builder.md`, "Error semantics", has the rules: an `.sql` runs
in autocommit up to its first failing statement, and an `.xml` runs in one transaction, taken
back whole on any error. Each probe below was a plan of small files over the official 5.4.8
database (`official-548/base/Civ5DebugDatabase.db`) with the text schema attached as
`Localization`, read back from the database it wrote and from its `Database.log`.

- **XML the game takes.** Each of these loaded, its row there and nothing logged:
  - a Windows-1252 byte (`caf\xe9`, `\x96`) in a file that says it is UTF-8: the game stores the
    byte as it is;
  - `&nbsp;`, `&;`, `&amp b` and a bare `&` ("Tom & Jerry"): kept as they are written;
  - an end tag naming another element: `<Row ...></Defines><Row .../>` closes the row, and the
    second row is still in `Defines`;
  - a file that ends with elements open, in the middle of a tag, or in a comment never closed:
    what is complete loads;
  - two roots: the first loads, and nothing after it is read; a stray `</Stray>` that closes
    the root early ends the file the same way;
  - a `<GameInfo>` root: its `<Table>`, its rows and an `<Update>` of them load as under
    `<GameData>`. A `<Defines>` root makes `<Row>` the name of a table with no rows, and nothing
    loads; under `<Mod><GameData>`, `<GameData>` is such a table and its `<Defines>` fails the
    file ("'Row' or 'Delete' expected, got 'Defines'");
  - text before the root (`hello<GameData>`), an empty file, a file of a comment: nothing loads,
    and nothing is logged;
  - a tag with an attribute the game cannot read (`Name=X`, `Name` alone) is not there: an
    empty row is skipped and the rows around it load; the `<Value>` inside `<Row Name=BAD>`
    fails the file as an operation of `Defines`; a `</Row>` after such a start tag closes the
    table around it;
  - `<!foo>` and `<?xml?>` in the middle are passed over;
  - the value of an element is its first piece of text, trimmed: `abc<!-- c -->def` gives
    `abc`, `x<b>y</b>z` gives `x`, `abc<![CDATA[x]]>def` gives `abc`, `<![CDATA[q]]>tail` gives
    `tail`, and a CDATA section alone gives nothing. An attribute keeps its spaces;
  - `&#N;` and `&#xH;` give their character in UTF-8; `&#0;`, `&#;` and `&#x;` end the value
    there; one past U+10FFFF gives nothing.
- **XML the game fails, whole:** a `<Table>` of a table that is there ("table Defines already
  exists"); text for a language the game does not have ("no such table: Language_zh_CN", its
  English text and its `Defines` row gone too); a column named twice in a row, as attributes or
  as an attribute and an element ("Duplicate column names detected in <Row>"); an operation
  other than `Row`, `Update`, `Delete` and the like. An empty block of a table that is not
  there (`<Language_zh_CN/>`) is no failure.
- **XML the game cannot read either:** a numeric reference without its `;`, with `X`, or with a
  digit its base lacks (`&#233b`, `&#X41;`, `&#xZZ;`). In an attribute the game drops the row
  (`&#233b`) or stops reading the file there without a word (`&#X41;`, `&#xZZ;`). In the text
  of an element the loader crashes (an access violation in `CvGameDatabaseWin32Final
  Release.dll`).
- **A schema that can roll back.** A table declared `ON CONFLICT ROLLBACK` and a trigger that
  raises `ROLLBACK`: an `.sql` meeting either keeps its statements before and skips the rest; an
  `.xml` meeting either is taken back whole; the files before and after load. Each statement
  of an `.sql` is its own transaction, so a rollback takes back only that statement.
- **A transaction a mod left open.** An `.sql` of `BEGIN; ...; COMMIT;` that fails in between
  leaves its transaction open. The `.xml` and `.sql` after it load in it, and a `COMMIT` at the
  end keeps all of it: the session reads what was loaded in it. A later `BEGIN` fails ("cannot
  start a transaction within a transaction"), which ends that file at its first statement. An
  `.xml` that fails in it takes back all of it, from the `BEGIN` on, and the files after that
  load on their own. Left open to the end, the builder cannot detach the text database and
  writes nothing from the `BEGIN` on.

## The decision

- **An `.sql` runs up to its first failing statement.** The merge runs the files in one
  transaction of its own, much faster than one per statement, and that gives the database the
  game builds: SQLite takes back a failing statement alone inside a transaction as well, so
  what ran before it stays, and the rest of the file is not run. The queued `ALTER TABLE ...
  ADD` and `RENAME` (`PendingAlters`) take only statements SQLite would run as they are: a
  duplicate column, a missing table or a rename SQLite would refuse runs at once and fails at
  its own place in the file. A queued column is kept like any other statement before the
  failure.
- **Where a failure takes back more, the merge does what the game does** (`Tx` in
  `crates/modpack/src/apply.rs`):
  - With a schema that can roll back, the files run outside the transaction of the merge, as
    in the game: each statement of an `.sql` on its own, each `.xml` in a transaction of its own.
    Only a file with the word `ROLLBACK` in it can make such a schema, and such a file runs on
    its own already, so the schema is looked at once at the start and again after each of those.
  - A transaction a mod left open is kept: the files after it run in it, a later `BEGIN` fails
    as in the game, and an `.xml` that fails in it takes back all of it, the watch forgetting
    what it recorded since. Its sentence says so: "with it, the game takes back all that was
    loaded since own.sql, which left a transaction open". The last commit keeps what is left,
    as the session of the game reads it.
- **An `.xml` that fails anywhere is taken back whole**, through a `SAVEPOINT` per file. That
  covers a row that is already there (no longer skipped row by row), a table that is not there,
  a `<Table>` of one that is (a plain `CREATE TABLE`, no longer `IF NOT EXISTS`: nothing the
  merge does before the files of the mods creates a table), text for a language the game does
  not have (no longer skipped with a line in the log), a column named twice, and an operation
  the game does not know. Queued schema edits that the file touches are written before its
  savepoint, so taking the file back does not take them back too. The watch that says whose
  rows are whose (ADR-0034, and the amendment of ADR-0017) forgets what it saw the file do, and
  the id triggers it put on tables for it, and forgets the rows of a statement that fails. A row
  added later in the same place is not put down to the mod of the file taken back.
- **The XML is read as the game reads it** (`crates/modpack/src/gamedata.rs`), every case in
  "XML the game takes" above: what loads in the game loads in the pack, as far as it loads in
  the game. The bytes that are not UTF-8 are read as the Windows-1252 characters they stand for,
  as an `.sql` is since 2.1.8: the pack holds the dash the mod meant, where the game holds the
  byte.
- **Then the next file and the next mod**, of the player or of what the launcher installs.
- **What the game does not do stops the build.** A file the launcher cannot read - another
  program holds it, a sharing violation on Windows, a panic in the reader - is no failure of
  the file: the game reads it. Nor is a numeric reference the game cannot read either, where
  it drops a row, stops reading or crashes, and the merge does not copy which. The build stops,
  naming the file and whose it is, with the step: "Could not read held.sql in the mod "Mine".
  Close any program that has it open, then try again.", or for the XML "Untick that mod, or ask
  its author to fix the file, then try again."
- **Each failure is said where the result is**, as the findings of the check are. The merge
  hands back a `FailedUpdate` for each file, with its owner, whether what ran before stays, the
  reason in the words of a player, and what SQLite or the reader said. The Core writes the last to
  the log first, as `Database.log` has it, the file and the message, for whoever fixes the file.
  Then it makes one sentence of each: the file, whose it is, the reason, "The game skips the
  rest of that file, and so does the pack" (an `.sql`), or "The game leaves out the whole file,
  and so does the pack" (an `.xml`), and the step. For a mod of the player: "If the mod does not
  work as it should, untick it or ask its author for an update." The sentences go to the log,
  and to a red notice under the result line, above the findings of the check, since a file
  that stopped part way explains some of them (the preview `modpack-with-failing-files`). The
  data check of a Mods Deployment (`run_data_check`) runs the same merge, so it takes failing
  files the same way and says them the same way. Check of a Local Repo lists them and no longer
  calls such a checkout clean. Before, a failing file only made the check say it was skipped.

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
  'More options', 'Storage', then try again") and `FRESH_BASE_STEPS` on hover (the preview
  `base-holds-the-community-patch`). A merge that starts from the kept data of the installed
  mods starts from a copy held to it already.
- **Otherwise a file of the installed mods is loaded as the game loads it**, like one of the
  player. Its sentence names the folder it is in ("(1) Community Patch"). From a published
  Version it says that the file is not from a mod the player ticked, then gives the step in
  visible text, since a copy that is not clean is the usual cause: "Press 'Clear stored data'
  under 'More options', 'Storage', then build the modpack again. If the file fails again, it
  fails in the game too." A copy taken anew is held to all the rules of ADR-0011, so a failure
  that comes back is in the files themselves. From a Local Repo the usual cause is a change in
  the checkout, so the sentence says "... in "(1) Community Patch" of the checkout failed: ..."
  and no step about the copy.
- **The data of the installed mods is not kept** (`modpack-kept`) when one of their files
  failed: a build that starts from it would not say so. The next build merges them again and
  says it again.

## Checked

- The fast suite holds each measured case on miniature schemas
  (`crates/modpack/tests/assembler.rs`, "a file that fails" and "what the reader of the game
  takes"): the `.sql`, both `.xml` files of the game, a table an `.xml` taken back declares, a
  `<Table>` of a table that is there, text for a language not there, a file failing inside its
  own transaction, an `.xml` failing in it, a schema that can roll back, columns added before a
  failure, the copy holding the Community Patch, a failing installed file said by every build,
  a file the launcher cannot read, and one test for each kind of XML the game takes. The watch
  is held in "whose a broken row is": the rows and the id triggers of a file taken back, and
  the rows of a failing statement. The sentences of the Core, and the line for the log, are
  held in `crates/core/tests/modpack.rs`, `data_check.rs` and `repo_check.rs`. Switching off
  the schema check, or the taking back of a transaction a mod left open, fails its test.
- On real data, before and after this change, with the map packs left out: Vox Populi 5.5.1
  alone (423 files) and with the ten other mods of the modpack on this machine (431 files) dump
  the same bytes, with no failure, and the merge takes as long: 2.0 to 2.6 s in a debug build
  either way with the savepoints, run one after the other; with the reader of the game and the
  transaction kept as the game would have it, 1.6 to 1.9 s against 1.6 to 1.7 s for the build
  before them, run one after the other on the same busy machine.
- The three probe files after Vox Populi 5.5.1 on the copy on this machine, through
  `real_merge.rs`: the merge says the three failed, and its `Defines` hold what the game held -
  `PROBE_SQL_A` and none of the other five, `MAX_CITY_HIT_POINTS` 250.

## Consequences

- A mod that loads through the Mods menu goes into a pack, loaded as far as the game loads it,
  and the page says which of its files fail and how far.
- A pack with a mod whose `.xml` adds a row that is already there, declares a table that is
  there, or has text for a language the game does not have, no longer holds the rest of that
  file. InGame Editor+ ships `IGE_ZH_CN.xml`, which now fails, as in the game. The code of such
  a pack differs from one built by 2.1.9, so players building it together need the same
  launcher.
- Measured, and not done as the game does:
  - An apostrophe in an attribute value is stored twice by the game (`Text="a'b"`, `&apos;` and
    `&#39;` alike give `a''b`, in a `<Where>` as in a `<Row>`); in the text of an element it is
    stored once. The merge stores it once everywhere. Doing as the game does would change the
    text of packs with such values; no database file of Vox Populi 5.5.1 has one. Left for a
    decision of the owner.
  - A `default` of a `<Column>` with an apostrophe fails the file in the game, which writes it
    into its `CREATE TABLE` as it is; the merge quotes it, and the table is made.
  - A byte that is not UTF-8 is the Windows-1252 character it stands for in the pack, and the
    byte itself in the game (above).
  - A numeric reference the game cannot read stops the build (above).
  - A transaction a mod left open ends where the merge commits: before each file of a mod of
    the player when the merge records whose rows are whose (a pack with mods of the player, and
    the data check), and after the last file of the installed mods. An `.xml` that fails after
    that takes back only itself, where in the game it would take back all since the `BEGIN`.
    No mod seen here leaves one open: no `.sql` of Vox Populi 5.5.1 or of the mods on this
    machine begins, commits or rolls back a transaction (searched 2026-12-21).
- Not measured, since only the game can show it: what the game does with a transaction a mod
  left open once it has loaded the mods. The loader leaves it open, and the session reads what
  was loaded in it, so the merge keeps it. The Err Probe method in the game can settle it.
- A queued column whose definition SQLite cannot read fails when the queue is written, not at
  its own statement, and stops the build as before. No mod seen here has one.
