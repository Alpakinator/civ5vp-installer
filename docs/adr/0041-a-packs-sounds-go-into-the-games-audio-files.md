# A pack's sounds go into the game's audio files

A mod adds a sound as rows: a define in `Audio_Sounds` (the sound's name and its file), and a
script in `Audio_2DSounds` or `Audio_3DSounds` (what the game plays by name, at what volume).
The game reads those tables into its audio system only for a mod that asks for it,
`<ReloadAudioSystem>1</ReloadAudioSystem>` in its modinfo, when the Mods menu activates it. A
pack activates no mod: its dump puts the rows in the database, and the audio system never
reads them. Vox Populi brings 147 sounds this way (the Great Writers' quotes, the wonder
speeches, the event-choice sound, the Yamato's cannon), and a player's mod its own.

Measured in the real game, a Vox Populi pack in a test copy (2026-12-06), playing each sound
by name with `Events.AudioPlay2DSound`: without the files below, Vox Populi's
`AS2D_GREAT_WRITER_W__010` and "Elephant Sound When Circus Built"'s `AS2D_ELEPHANT_TRUMPETING`
both ended in `Runtime Error: Sound cannot be found`, while the game's own sound played. With
them, all of these played, `AS2D_EVENT_CHOICE` (a `DynamicResident` sound) too. A 3D sound
plays from a unit's animation, not by name: Vox Populi's one, the Yamato's cannon
(`AS3D_UNIT_YAMATO_CANNON`), was heard in a recording of five Yamato attacks (2026-12-08). Each
shot's loudest 50 ms reached 5,830-6,670 RMS with the pack's 3D file and 3,807-4,733 without it,
where the cannon is not registered and the attack's other sounds play alone.

What the audio system does read at every start is the XML of the game's folders, by file name
(`Sounds/XML/*AudioDefines*.xml`, `*2DScripts*.xml`, `*3DScripts*.xml`), and a file of the
same name in a pack's `Override` takes the place of the game's. Gedemon's MP Modpacks Maker
wrote the database's sounds into `AudioDefinesExpansion1.xml` and `Audio2DScriptsExpansion1.xml`
for this. Vox Populi's own Modpack Maker, and this installer until now, did not.

## The decision

- **The pack carries its own copies of Gods and Kings' three audio files**,
  `AudioDefinesExpansion1.xml`, `Audio2DScriptsExpansion1.xml` and
  `Audio3DScriptsExpansion1.xml`, in `Override`: each is the game's file with every row of
  its table in the merged database added at the end of its list. A file is written only where
  the merged database holds rows for it.
- **Gods and Kings' files, not Brave New World's.** Either works: the same pack with its sounds
  in `AudioDefinesExpansion2.xml`, `Audio2DScriptsExpansion2.xml` and
  `Audio3DScripts_Inherited_Expansion2.xml` instead (Brave New World has no 3D file of its own)
  played the same sounds, Brave New World's own caravan sound from the replaced file and a
  Gods and Kings sound from the untouched one too, while a made-up name failed (2026-12-08).
  Gods and Kings' are taken because Gedemon's maker used them, and because Brave New World
  declares nearly all of their sounds again: a mistake in them would cost the least.
- **The game's own entries stay.** Gedemon's files held the mods' sounds alone. Brave New
  World declares Gods and Kings' sounds again (its `_Inherited_Expansion2` files) except four:
  Gods and Kings' menu music, the Dromon's flame and the airship's two (scripts in the
  `Expansion` folder, which Brave New World still loads, play the last three). A mod's sound of the
  same name as one of the game's takes its place, as its row does in the database.
- **Only the elements the game's own files use are written**, each only where the row differs
  from the column's default (`SoundType` and the two volumes always). Every sound loads
  `STREAMED`, as in Gedemon's maker, which found the other load types failed for a mod's loose
  file; Vox Populi's `DynamicResident` event-choice sound played streamed.
- **The rows stay in the dump as well**: a mod's Lua may read them through `GameInfo`.
- **A data check of a Mods install writes none**: the Mods menu reloads the audio itself.

## Consequences

- A pack's sounds play, Vox Populi's among them. Packs built before this lack them; building
  again adds them.
- The files are the same on every machine with the same game, so a shared pack's code still
  matches.
- If a later game update changed Gods and Kings' audio files, the pack would carry the new
  ones: they are read from the player's game at every build, never shipped.
