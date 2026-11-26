//! Rule 6: the Claimed Folders and Claimed Files the Core acts on are the ones `CONTEXT.md` names.

use std::path::Path;

use civ5vp_core::{ClaimedFile, ClaimedFolder};

#[test]
fn every_claimed_folder_and_file_is_named_in_context_md() {
    let context =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../CONTEXT.md"))
            .unwrap();
    // From the Claimed Folders entry to the next term, Sync: the two entries and their notes.
    let start = context
        .find("**Claimed Folders**")
        .expect("CONTEXT.md defines **Claimed Folders**");
    let end = context[start..]
        .find("**Sync**")
        .map_or(context.len(), |offset| start + offset);
    let entries = &context[start..end];

    let claimed = ClaimedFolder::ALL
        .iter()
        .flat_map(|folder| folder.folder_names().iter().copied())
        .chain(ClaimedFile::ALL.iter().map(|file| file.file_name()));
    let unnamed: Vec<&str> = claimed
        .filter(|name| !entries.contains(&format!("`{name}`")))
        .collect();
    assert!(
        unnamed.is_empty(),
        "CODING_STANDARDS.md rule 6: the Claimed Folders and Claimed Files are the closed set \
         CONTEXT.md states, because they bound what the installer may delete in a player's game. \
         crates/core/src/claimed.rs claims {unnamed:?}, which CONTEXT.md's Claimed Folders and \
         Claimed Files entries do not name. Name each there, in backticks, in the same commit."
    );
}
