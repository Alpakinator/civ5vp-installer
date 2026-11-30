# An install is cancelled until it writes the game, and not after

An install can take a long time - a first download of the build tools, a compile of minutes, a
64-bit link of ten - and there was no way to stop one but to close the window. The owner asked
for a Cancel button under the bar, in its middle, that cancels safely and reverts what was
changed (2026-11-30).

## The decision

**Cancel** stands in the row under the bar - on the bar's middle, beside the line on the left
that says what is running (owner, the same day) - for an install only. It stops the
run while it prepares, and is refused once the run writes the game.

The Core already keeps the two apart: fetch, build and the Modpack's assembly write only the
App Data Store, and the game is not touched until all of them have succeeded
(`Core::execute`). So there is nothing to revert. A run cancelled while it prepares has not
changed the game; the Sync that follows takes seconds, and is never stopped halfway - a game
half written is exactly what Cancel must never leave.

One **Cancel Token** decides which it is. It is *running*, then either *cancelled* - asked for
by the shell - or *committed* - taken by the Core immediately before its first write to the
game - whichever is first, and never the other after it. A click that arrives as the Sync
begins therefore either stops the run with nothing written, or is refused and the button
greys with the reason; it cannot land between the two.

The token travels in the `ProgressReporter` the boundaries already receive, so what runs long
can see it and stop: the downloads between reads, the git fetch and checkout through the
interrupt flag of the library, the unpacking between files, the compile jobs and the link by
killing the process, the Modpack's assembly between its steps. Whatever such a step returns
once cancelled, the Core reports `InstallError::Cancelled` - not a failure, no red notice, no
report to copy - and the page says "Cancelled. Your game is unchanged."

## Consequences

- What a cancelled run had prepared stays, as an interrupted one leaves it, and the next run
  carries on from it: a download from its partial file, the build from its object files. The
  caches were already made for a run that dies - a marker written last, a hash beside every
  file trusted - and a cancel is that, asked for.
- A 64-bit compile that is cancelled does not fall back to the DLL of the release (ADR-0023):
  the fallback is for a compile that failed.
- An uninstall and a check have no Cancel: the first only writes the game, the second takes
  seconds.
- A tool's process is watched every 10 ms rather than waited for, which is what lets a cancel
  end it.
