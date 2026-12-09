//! Parts of a mod (ADR-0029): a mod that brings its changes as several database files can be
//! played with some of them left out - what a player does by hand when they delete the files
//! they do not want.
//!
//! A **part** is one file the mod's `.modinfo` has the game run into its database when the
//! mod is switched on (`OnModActivated > UpdateDatabase`). Nothing here knows any mod: which
//! parts there are is read from the `.modinfo`, and whether one can be left out is worked out
//! from the mod's files, the same way for every mod.
//!
//! **What can be left out.** A part *adds* names: the rows it inserts under a `Type`, `Tag`
//! or `Name`, the tables it creates and keeps, the columns it adds. Another file of the mod
//! *uses* a part when one of those names stands anywhere in it. A part goes out together with
//! every part that uses it, and comes back together with every part it uses - the rule the
//! game's Mods menu has for mods. A part that something other than a part uses - the mod's
//! Lua, its interface - stays, and so does a part whose additions cannot be read off its text:
//! one that works its names out as it runs, or sets a trigger. That errs to the safe side: a
//! part is offered only when leaving it out leaves nothing in the mod pointing at what is gone.
//! What it cannot see is meaning - two parts that only change numbers of the same unit are
//! independent here, whatever their author balanced them for.
//!
//! **How a part is left out.** Its `UpdateDatabase` line is taken out of the `.modinfo`, and
//! the `.modinfo` as the mod came is kept beside it under [`ALL_PARTS_SUFFIX`]. The game reads
//! only the `.modinfo`; a Modpack is built from it too. Every part back in puts the kept file
//! back and removes the copy, and the mod is byte for byte what it was.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::error::InstallError;
use crate::{modinfo, tree, xml_scan};

/// Added to the `.modinfo`'s file name: the `.modinfo` as the mod came, kept while parts are
/// left out. Not a `.modinfo` by its name, so the game does not take it for a second mod.
pub(crate) const ALL_PARTS_SUFFIX: &str = ".all-parts";

/// One part of a mod.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModPart {
    /// Its file, as the `.modinfo` names it.
    pub file: String,
    /// Whether the game runs it.
    pub on: bool,
    /// Why it cannot be left out, when it cannot.
    pub fixed: Option<String>,
    /// The parts whose additions it uses: they come back with it.
    pub uses: Vec<String>,
    /// The parts that use what it adds: they go out with it.
    pub used_by: Vec<String>,
}

impl ModPart {
    /// The file's name without `.sql` or `.xml`, as the list shows it.
    pub fn label(&self) -> String {
        let file = self.file.replace('\\', "/");
        match file.rsplit_once('.') {
            Some((stem, extension))
                if extension.eq_ignore_ascii_case("sql") || extension.eq_ignore_ascii_case("xml") =>
            {
                stem.to_owned()
            }
            _ => file,
        }
    }
}

/// The parts of a mod, in the order the game runs them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModParts {
    pub parts: Vec<ModPart>,
}

impl ModParts {
    /// Whether there is anything for a player to choose: a part that can be left out.
    pub fn offers_a_choice(&self) -> bool {
        self.parts.len() > 1 && self.parts.iter().any(|part| part.fixed.is_none())
    }
}

/// The `.modinfo` of a mod as it is now and as it came.
struct Standing {
    modinfo: PathBuf,
    kept: PathBuf,
    /// What the game reads.
    current: String,
    /// With every part in. The same as `current` when none is left out.
    original: String,
}

impl Standing {
    fn left_out(&self) -> BTreeSet<String> {
        let on: BTreeSet<String> = entries(&self.current).into_iter().collect();
        entries(&self.original)
            .into_iter()
            .filter(|file| !on.contains(file))
            .collect()
    }
}

fn kept_path(modinfo: &Path) -> PathBuf {
    let mut name = modinfo.file_name().unwrap_or_default().to_os_string();
    name.push(ALL_PARTS_SUFFIX);
    modinfo.with_file_name(name)
}

fn read_utf8(path: &Path) -> Option<String> {
    String::from_utf8(std::fs::read(path).ok()?).ok()
}

/// `None` for a folder without a `.modinfo` this can read as text.
fn standing(mod_root: &Path) -> Option<Standing> {
    let modinfo = modinfo::find(mod_root).ok()??;
    let current = read_utf8(&modinfo)?;
    let kept = kept_path(&modinfo);
    // The kept file counts only while it is this `.modinfo` with lines taken out. A mod the
    // player has since replaced or edited is what it is now.
    let original = read_utf8(&kept)
        .filter(|original| {
            let on: BTreeSet<String> = entries(&current).into_iter().collect();
            let off: BTreeSet<String> = entries(original)
                .into_iter()
                .filter(|file| !on.contains(file))
                .collect();
            !off.is_empty() && without_actions(original, &off) == current
        })
        .unwrap_or_else(|| current.clone());
    Some(Standing {
        modinfo,
        kept,
        current,
        original,
    })
}

/// Every `OnModActivated > UpdateDatabase` element of `masked` - a `.modinfo` with its
/// comments masked - with the file it names.
fn actions(masked: &str) -> Vec<(xml_scan::Element, String)> {
    let mut found = Vec::new();
    for all in xml_scan::elements(masked, 0..masked.len(), "Actions") {
        for active in xml_scan::elements(masked, all.inner.clone(), "OnModActivated") {
            for action in xml_scan::elements(masked, active.inner.clone(), "UpdateDatabase") {
                let file = modinfo::unescape_xml(xml_scan::text(masked, &action));
                if !file.is_empty() {
                    found.push((action, file));
                }
            }
        }
    }
    found
}

/// The files a `.modinfo` has the game run into its database, in its order, each once.
fn entries(modinfo: &str) -> Vec<String> {
    let masked = xml_scan::mask_comments(modinfo);
    let mut seen = BTreeSet::new();
    actions(&masked)
        .into_iter()
        .map(|(_, file)| file)
        .filter(|file| seen.insert(file.clone()))
        .collect()
}

/// `modinfo` without the `UpdateDatabase` lines of the files in `off`: a line that holds
/// nothing else goes whole, with its line break, and no other byte changes.
fn without_actions(modinfo: &str, off: &BTreeSet<String>) -> String {
    let masked = xml_scan::mask_comments(modinfo);
    let mut cuts: Vec<Range<usize>> = Vec::new();
    for (action, file) in actions(&masked) {
        if !off.contains(&file) {
            continue;
        }
        let after = &modinfo[action.end..];
        let blank = after.len() - after.trim_start_matches([' ', '\t']).len();
        let line_break = if after[blank..].starts_with("\r\n") {
            Some(2)
        } else if after[blank..].starts_with('\n') {
            Some(1)
        } else {
            None
        };
        cuts.push(
            match (xml_scan::line_start_before(modinfo, action.start), line_break) {
                (Some(line_start), Some(line_break)) => {
                    line_start..action.end + blank + line_break
                }
                _ => action.start..action.end,
            },
        );
    }
    let mut result = String::with_capacity(modinfo.len());
    let mut from = 0;
    for cut in cuts {
        result.push_str(&modinfo[from..cut.start]);
        from = cut.end;
    }
    result.push_str(&modinfo[from..]);
    result
}

/// How many of a mod's parts are on, and how many it has: for the list, read from the
/// `.modinfo` alone. `None` for a mod with fewer than two.
pub(crate) fn counts(mod_root: &Path) -> Option<(usize, usize)> {
    let standing = standing(mod_root)?;
    let all = entries(&standing.original).len();
    (all > 1).then(|| (entries(&standing.current).len(), all))
}

/// The files of the mod at `mod_root` that are left out, as its `.modinfo` names them.
pub(crate) fn left_out(mod_root: &Path) -> Vec<String> {
    standing(mod_root).map_or_else(Vec::new, |standing| standing.left_out().into_iter().collect())
}

/// The `.modinfo` of the mod at `mod_root` and the copy kept of it as the mod came, when
/// parts are left out: what stands for the first when the mod is compared with a download.
pub(crate) fn as_it_came(mod_root: &Path) -> Option<(PathBuf, PathBuf)> {
    let standing = standing(mod_root)?;
    (standing.current != standing.original).then_some((standing.modinfo, standing.kept))
}

// ---- what a file adds ---------------------------------------------------------------------

/// One piece of SQL text.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A keyword, a name - quoted as a name or not - or a number.
    Word(String),
    /// A string literal's content.
    Text(String),
    Punctuation(char),
}

/// `sql` without its comments, as tokens.
fn tokens(sql: &str) -> Vec<Token> {
    let characters: Vec<char> = sql.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while at < characters.len() {
        let character = characters[at];
        let next = characters.get(at + 1).copied();
        if character.is_whitespace() {
            at += 1;
        } else if character == '-' && next == Some('-') {
            while at < characters.len() && characters[at] != '\n' {
                at += 1;
            }
        } else if character == '/' && next == Some('*') {
            at += 2;
            while at < characters.len()
                && !(characters[at] == '*' && characters.get(at + 1) == Some(&'/'))
            {
                at += 1;
            }
            at += 2;
        } else if character == '\'' {
            let mut text = String::new();
            at += 1;
            while at < characters.len() {
                if characters[at] == '\'' {
                    // Doubled, it is a quote inside the text.
                    if characters.get(at + 1) == Some(&'\'') {
                        text.push('\'');
                        at += 2;
                        continue;
                    }
                    break;
                }
                text.push(characters[at]);
                at += 1;
            }
            at += 1;
            found.push(Token::Text(text));
        } else if character == '"' || character == '`' || character == '[' {
            let close = if character == '[' { ']' } else { character };
            let mut name = String::new();
            at += 1;
            while at < characters.len() && characters[at] != close {
                name.push(characters[at]);
                at += 1;
            }
            at += 1;
            found.push(Token::Word(name));
        } else if character.is_alphanumeric() || character == '_' {
            let mut word = String::new();
            while at < characters.len()
                && (characters[at].is_alphanumeric() || characters[at] == '_')
            {
                word.push(characters[at]);
                at += 1;
            }
            found.push(Token::Word(word));
        } else {
            found.push(Token::Punctuation(character));
            at += 1;
        }
    }
    found
}

fn is_word(token: Option<&Token>, word: &str) -> bool {
    matches!(token, Some(Token::Word(found)) if found.eq_ignore_ascii_case(word))
}

fn word_at(statement: &[Token], at: usize) -> Option<String> {
    match statement.get(at) {
        Some(Token::Word(word)) => Some(word.to_ascii_lowercase()),
        _ => None,
    }
}

/// `tokens` cut where `at_cut` says so outside every bracket.
fn split_outside_brackets(tokens: &[Token], at_cut: impl Fn(&Token) -> bool) -> Vec<&[Token]> {
    let mut pieces = Vec::new();
    let mut depth = 0_usize;
    let mut from = 0;
    for (at, token) in tokens.iter().enumerate() {
        match token {
            Token::Punctuation('(') => depth += 1,
            Token::Punctuation(')') => depth = depth.saturating_sub(1),
            _ if depth == 0 && at_cut(token) => {
                pieces.push(&tokens[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    pieces.push(&tokens[from..]);
    pieces
}

/// The position just past the bracket that closes the one opened at `open`.
fn past_bracket(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        match token {
            Token::Punctuation('(') => depth += 1,
            Token::Punctuation(')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// What stands between the bracket that opens `tokens` and the one that closes it at `end`
/// (as [`past_bracket`] gives it). A file that ends on the opening bracket - a truncated
/// `INSERT INTO Units (` - has nothing inside: slicing `1..end - 1` there panicked, on the
/// background thread that lists a mod's parts, which then started again every frame and no
/// mod's parts were ever listed (found 2026-12-05).
fn inside_brackets(tokens: &[Token], end: usize) -> &[Token] {
    tokens.get(1..end.saturating_sub(1)).unwrap_or_default()
}

/// The columns a row is known by to the rest of the game's data: its key as other rows name
/// it.
fn is_key_column(column: &str) -> bool {
    ["type", "tag", "name"]
        .iter()
        .any(|key| column.eq_ignore_ascii_case(key))
}

/// One word, as a name another file could hold.
fn as_name(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || c == '_'))
        .then(|| text.to_ascii_lowercase())
}

/// The value a field of an INSERT gives, when it is one string and nothing worked out:
/// `'UNIT_X'`, or `'UNIT_X' AS Type`.
fn plain_text(field: &[Token]) -> Option<&str> {
    match field {
        [Token::Text(text)] | [Token::Text(text), Token::Word(_)] => Some(text),
        [Token::Text(text), as_word, Token::Word(_)] if is_word(Some(as_word), "as") => Some(text),
        _ => None,
    }
}

/// What a file adds, as lowercase names; or why that cannot be read off its text.
type Adds = Result<BTreeSet<String>, String>;

const WORKED_OUT: &str = "it works out the names of what it adds as it runs";

fn sql_adds(sql: &str) -> Adds {
    let all = tokens(sql);
    let statements = split_outside_brackets(&all, |token| *token == Token::Punctuation(';'));
    let mut created: BTreeSet<String> = BTreeSet::new();
    let mut dropped: BTreeSet<String> = BTreeSet::new();
    let mut names: BTreeSet<String> = BTreeSet::new();
    // Each INSERT: its table, and the names its rows are known by.
    let mut inserted: Vec<(String, BTreeSet<String>)> = Vec::new();

    for statement in statements {
        let Some(first) = word_at(statement, 0) else {
            continue;
        };
        match first.as_str() {
            "create" => {
                let mut at = 1;
                while ["temp", "temporary", "unique", "virtual"]
                    .iter()
                    .any(|word| is_word(statement.get(at), word))
                {
                    at += 1;
                }
                let kind = word_at(statement, at).unwrap_or_default();
                at += 1;
                if is_word(statement.get(at), "if") {
                    at += 3;
                }
                match kind.as_str() {
                    // It runs on what other files do: nothing here can say what leaving it
                    // out changes.
                    "trigger" => return Err("it sets a trigger".to_owned()),
                    "table" | "view" => {
                        if let Some(name) = word_at(statement, at) {
                            created.insert(name);
                        }
                    }
                    _ => {}
                }
            }
            "drop" => {
                let mut at = 2;
                if is_word(statement.get(at), "if") {
                    at += 2;
                }
                if is_word(statement.get(1), "table")
                    && let Some(name) = word_at(statement, at)
                {
                    dropped.insert(name);
                }
            }
            "alter" => {
                // ALTER TABLE t ADD [COLUMN] c
                let mut at = 3;
                if !is_word(statement.get(at), "add") {
                    return Err("it changes a table in a way the launcher does not read".to_owned());
                }
                at += 1;
                if is_word(statement.get(at), "column") {
                    at += 1;
                }
                if let Some(column) = word_at(statement, at) {
                    names.insert(column);
                }
            }
            "insert" | "replace" => {
                let Some(into) = statement.iter().position(|token| is_word(Some(token), "into"))
                else {
                    continue;
                };
                let Some(table) = word_at(statement, into + 1) else {
                    continue;
                };
                inserted.push((table, insert_adds(&statement[into + 2..])?));
            }
            // WITH ... INSERT: rows from a query this does not follow.
            "with"
                if statement.iter().any(|token| {
                    is_word(Some(token), "insert") || is_word(Some(token), "replace")
                }) =>
            {
                return Err(WORKED_OUT.to_owned());
            }
            _ => {}
        }
    }

    // A table made and dropped again here is this file's scratch paper, and so are its rows.
    for (table, added) in inserted {
        if !created.contains(&table) {
            names.extend(added);
        }
    }
    names.extend(created.difference(&dropped).cloned());
    Ok(names)
}

/// The names the rows of one INSERT are known by. `rest` is what follows the table's name.
fn insert_adds(rest: &[Token]) -> Adds {
    let mut names = BTreeSet::new();
    let (columns, body) = if rest.first() == Some(&Token::Punctuation('(')) {
        let end = past_bracket(rest, 0);
        let columns: Vec<String> =
            split_outside_brackets(inside_brackets(rest, end), |token| {
                *token == Token::Punctuation(',')
            })
            .into_iter()
            .map(|column| word_at(column, 0).unwrap_or_default())
            .collect();
        (Some(columns), &rest[end..])
    } else {
        (None, rest)
    };
    let rows: Vec<Vec<&[Token]>> = if is_word(body.first(), "values") {
        // VALUES (a, b), (c, d)
        split_outside_brackets(&body[1..], |token| *token == Token::Punctuation(','))
            .into_iter()
            .filter(|row| row.first() == Some(&Token::Punctuation('(')))
            .map(|row| {
                split_outside_brackets(inside_brackets(row, past_bracket(row, 0)), |token| {
                    *token == Token::Punctuation(',')
                })
            })
            .collect()
    } else if is_word(body.first(), "select") {
        if columns.is_none() {
            return Err("it adds rows without naming their columns".to_owned());
        }
        // SELECT a, b FROM ... UNION SELECT c, d
        split_outside_brackets(body, |token| {
            ["union", "except", "intersect"]
                .iter()
                .any(|word| is_word(Some(token), word))
        })
        .into_iter()
        .map(|select| {
            let mut from = 0;
            while ["select", "all", "distinct"]
                .iter()
                .any(|word| is_word(select.get(from), word))
            {
                from += 1;
            }
            let fields = split_outside_brackets(&select[from..], |token| {
                is_word(Some(token), "from")
            });
            split_outside_brackets(fields[0], |token| *token == Token::Punctuation(','))
        })
        .collect()
    } else if is_word(body.first(), "default") {
        Vec::new()
    } else {
        return Err(WORKED_OUT.to_owned());
    };

    for row in rows {
        match &columns {
            Some(columns) => {
                for (at, column) in columns.iter().enumerate() {
                    if !is_key_column(column) {
                        continue;
                    }
                    match row.get(at).and_then(|field| plain_text(field)) {
                        Some(text) => names.extend(as_name(text)),
                        None => return Err(WORKED_OUT.to_owned()),
                    }
                }
            }
            // Which of them is the key is not said: every word of the row may be.
            None => {
                for field in row {
                    for token in field {
                        if let Token::Text(text) = token {
                            names.extend(as_name(text));
                        }
                    }
                }
            }
        }
    }
    Ok(names)
}

/// What a database XML file adds: the tables it defines, and the rows it puts in under a key.
fn xml_adds(xml: &str) -> Adds {
    let masked = xml_scan::mask_comments(xml);
    let Some(data) = xml_scan::first(&masked, 0..masked.len(), "GameData") else {
        return Err("it is not database XML the launcher reads".to_owned());
    };
    let mut names = BTreeSet::new();
    for (table, element) in xml_scan::children(&masked, data.inner.clone()) {
        if table.eq_ignore_ascii_case("Table") {
            names.extend(xml_scan::raw_attribute(&masked, &element, "name").and_then(as_name));
            continue;
        }
        for (kind, row) in xml_scan::children(&masked, element.inner.clone()) {
            // Update and Delete add nothing.
            if !["Row", "Replace", "InsertOrAbort", "InsertOrIgnore"]
                .iter()
                .any(|adding| kind.eq_ignore_ascii_case(adding))
            {
                continue;
            }
            for key in ["Type", "Tag", "Name"] {
                names.extend(xml_scan::raw_attribute(&masked, &row, key).and_then(as_name));
                names.extend(as_name(xml_scan::child_text(&masked, &row, key)));
            }
        }
    }
    Ok(names)
}

/// The rows a database file adds under a key, by table, both lowercase - each INSERT, and each
/// XML row, that can be read off the text; what is commented out adds nothing. What another
/// mod's data points at is looked for among these (ADR-0017).
pub(crate) fn keys_added(file: &Path) -> Vec<(String, BTreeSet<String>)> {
    let Some(text) = read_lossy(file) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if has_extension(file, &["sql"]) {
        let all = tokens(&text);
        for statement in split_outside_brackets(&all, |token| *token == Token::Punctuation(';')) {
            if !(is_word(statement.first(), "insert") || is_word(statement.first(), "replace")) {
                continue;
            }
            let Some(into) = statement.iter().position(|token| is_word(Some(token), "into")) else {
                continue;
            };
            let (Some(table), Ok(names)) = (
                word_at(statement, into + 1),
                insert_adds(statement.get(into + 2..).unwrap_or_default()),
            ) else {
                continue;
            };
            found.push((table, names));
        }
    } else if has_extension(file, &["xml"]) {
        let masked = xml_scan::mask_comments(&text);
        let Some(data) = xml_scan::first(&masked, 0..masked.len(), "GameData") else {
            return found;
        };
        for (table, element) in xml_scan::children(&masked, data.inner.clone()) {
            let mut names = BTreeSet::new();
            for (kind, row) in xml_scan::children(&masked, element.inner.clone()) {
                if !["Row", "Replace", "InsertOrAbort", "InsertOrIgnore"]
                    .iter()
                    .any(|adding| kind.eq_ignore_ascii_case(adding))
                {
                    continue;
                }
                for key in ["Type", "Tag", "Name"] {
                    names.extend(xml_scan::raw_attribute(&masked, &row, key).and_then(as_name));
                    names.extend(as_name(xml_scan::child_text(&masked, &row, key)));
                }
            }
            found.push((table.to_ascii_lowercase(), names));
        }
    }
    found
}

/// Every word of `text`, lowercase: what a name another file adds is looked for among.
fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .map(str::to_ascii_lowercase)
        .collect()
}

fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extensions
                .iter()
                .any(|wanted| extension.eq_ignore_ascii_case(wanted))
        })
}

/// Every file under `dir` that can name what a part adds: the mod's SQL, XML and Lua.
fn text_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(listed) = tree::sorted_entries(dir) else {
        return;
    };
    for path in listed {
        if path.is_dir() {
            text_files(&path, found);
        } else if has_extension(&path, &["sql", "xml", "lua"]) {
            found.push(path);
        }
    }
}

fn read_lossy(path: &Path) -> Option<String> {
    Some(String::from_utf8_lossy(&std::fs::read(path).ok()?).into_owned())
}

/// The parts of the mod at `mod_root`: which are on, and which can be left out. Reads every
/// SQL, XML and Lua file of the mod - not for a thread that draws.
pub fn mod_parts(mod_root: &Path) -> ModParts {
    let Some(standing) = standing(mod_root) else {
        return ModParts::default();
    };
    let files = entries(&standing.original);
    let on: BTreeSet<String> = entries(&standing.current).into_iter().collect();

    // Each part's file on the disk, what it adds, and the words in it.
    let paths: Vec<Option<PathBuf>> = files
        .iter()
        .map(|file| modinfo::resolve_case_insensitive(mod_root, file))
        .collect();
    let mut adds: Vec<Adds> = Vec::new();
    let mut part_words: Vec<BTreeSet<String>> = Vec::new();
    for path in &paths {
        let text = path.as_deref().and_then(read_lossy);
        adds.push(match (path, &text) {
            (Some(path), Some(text)) if has_extension(path, &["sql"]) => sql_adds(text),
            (Some(path), Some(text)) if has_extension(path, &["xml"]) => xml_adds(text),
            (Some(_), Some(_)) => Err("it is neither SQL nor XML".to_owned()),
            _ => Err("its file is not in the folder of the mod".to_owned()),
        });
        part_words.push(text.as_deref().map(words).unwrap_or_default());
    }

    // What every other file of the mod holds: its Lua, its interface, SQL the game is not
    // told to run. A part one of them uses stays.
    let mut others = Vec::new();
    text_files(mod_root, &mut others);
    // Compared whatever their case: on Windows the modinfo's spelling opens the file too,
    // so a part was found as `SQL/Units.sql` and listed as `Sql/units.sql`, and every part was
    // its own "other file that uses it" - all of them "It stays" (found 2026-12-05).
    // Case aside, then: Windows has no cheaper way to the disk's spelling.
    let key = |path: &PathBuf| path.to_string_lossy().to_lowercase();
    let part_paths: BTreeSet<String> = paths.iter().flatten().map(key).collect();
    let other_words: Vec<(String, BTreeSet<String>)> = others
        .iter()
        .filter(|path| !part_paths.contains(&key(path)))
        .filter_map(|path| {
            let name = path
                .strip_prefix(mod_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            Some((name, words(&read_lossy(path)?)))
        })
        .collect();

    let mut fixed: Vec<Option<String>> = vec![None; files.len()];
    // user -> the parts it uses, and the other way round, by position.
    let mut uses: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    let mut used_by: BTreeMap<usize, BTreeSet<usize>> = BTreeMap::new();
    for (part, added) in adds.iter().enumerate() {
        let added = match added {
            Ok(added) => added,
            Err(why) => {
                fixed[part] = Some(format!(
                    "This part cannot be left out: {why}, so the launcher cannot tell whether \
                     the rest of the mod needs it."
                ));
                continue;
            }
        };
        // Named with the thing it uses, as a player could look it up: "uses UNIT_NEW", where
        // "uses what it adds" left a player asking what that meant (a forum post, 2026-12-05).
        // Compared in lower case; the game's names are written in capitals.
        if let Some((name, thing)) = other_words.iter().find_map(|(name, held)| {
            let thing = added.iter().find(|thing| held.contains(*thing))?;
            Some((name, thing.to_uppercase()))
        }) {
            fixed[part] = Some(format!(
                "This part cannot be left out: {name} uses {thing}, which this part adds."
            ));
        }
        for (other, held) in part_words.iter().enumerate() {
            if other != part && added.iter().any(|name| held.contains(name)) {
                uses.entry(other).or_default().insert(part);
                used_by.entry(part).or_default().insert(other);
            }
        }
    }
    // A part that must stay keeps what it uses.
    loop {
        let mut changed = false;
        for part in 0..files.len() {
            if fixed[part].is_some() {
                continue;
            }
            let keeper = used_by
                .get(&part)
                .and_then(|users| users.iter().find(|user| fixed[**user].is_some()));
            if let Some(keeper) = keeper {
                let thing = match &adds[part] {
                    Ok(added) => added
                        .iter()
                        .find(|thing| part_words[*keeper].contains(*thing))
                        .map(|thing| thing.to_uppercase()),
                    Err(_) => None,
                };
                let keeper = &files[*keeper];
                fixed[part] = Some(match thing {
                    Some(thing) => format!(
                        "This part cannot be left out: {keeper} uses {thing}, which this part \
                         adds, and {keeper} cannot be left out either."
                    ),
                    None => format!(
                        "This part cannot be left out: {keeper} uses what this part adds, and \
                         {keeper} cannot be left out either."
                    ),
                });
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let named = |positions: Option<&BTreeSet<usize>>| -> Vec<String> {
        positions
            .into_iter()
            .flatten()
            .map(|position| files[*position].clone())
            .collect()
    };
    ModParts {
        parts: files
            .iter()
            .enumerate()
            .map(|(part, file)| ModPart {
                file: file.clone(),
                on: on.contains(file),
                fixed: fixed[part].clone(),
                uses: named(uses.get(&part)),
                used_by: named(used_by.get(&part)),
            })
            .collect(),
    }
}

fn refusal(message: impl Into<String>, detail: impl Into<String>) -> InstallError {
    InstallError::UnsupportedConfiguration {
        message: message.into(),
        detail: detail.into(),
    }
}

/// Write the `.modinfo` of `standing` with exactly `off` left out.
fn write(standing: &Standing, off: &BTreeSet<String>) -> Result<(), InstallError> {
    if off.is_empty() {
        tree::write_file(&standing.modinfo, standing.original.as_bytes())?;
        return tree::remove_file_if_present(&standing.kept);
    }
    // The copy first: the mod as it came is never only in memory.
    tree::write_file(&standing.kept, standing.original.as_bytes())?;
    tree::write_file(
        &standing.modinfo,
        without_actions(&standing.original, off).as_bytes(),
    )
}

/// Leave the part `file` of the mod at `mod_root` out, or put it back. The parts that use it
/// go out with it; the parts it uses come back with it. Those others, as the `.modinfo`
/// names them. Never called while the game runs.
pub fn set_mod_part(mod_root: &Path, file: &str, on: bool) -> Result<Vec<String>, InstallError> {
    let standing = standing(mod_root).ok_or_else(|| {
        refusal(
            "The .modinfo of that mod could not be read.",
            format!("parts: no readable .modinfo in {}", mod_root.display()),
        )
    })?;
    let parts = mod_parts(mod_root).parts;
    let asked = parts.iter().find(|part| part.file == file).ok_or_else(|| {
        refusal(
            "That mod has no such part.",
            format!("parts: {} has no {file:?}", mod_root.display()),
        )
    })?;
    if let Some(why) = asked.fixed.as_ref().filter(|_| !on) {
        return Err(refusal(
            why.clone(),
            format!("parts: {file:?} of {}", mod_root.display()),
        ));
    }
    // Everything the change carries along, through as many parts as it reaches.
    let mut carried: BTreeSet<String> = BTreeSet::from([file.to_owned()]);
    let mut reach = vec![asked];
    while let Some(part) = reach.pop() {
        for next in if on { &part.uses } else { &part.used_by } {
            if carried.insert(next.clone())
                && let Some(found) = parts.iter().find(|part| &part.file == next)
            {
                reach.push(found);
            }
        }
    }
    let mut off = standing.left_out();
    for name in &carried {
        if on {
            off.remove(name);
        } else {
            off.insert(name.clone());
        }
    }
    write(&standing, &off)?;
    carried.remove(file);
    Ok(carried
        .into_iter()
        .filter(|name| {
            parts
                .iter()
                .any(|part| &part.file == name && part.on != on)
        })
        .collect())
}

/// Leave out of the mod at `mod_root` every part of `wanted` that it has and that can be left
/// out without taking another with it: what was chosen for the version before, carried to
/// the one that replaced it.
pub(crate) fn leave_out(mod_root: &Path, wanted: &[String]) -> Result<(), InstallError> {
    if wanted.is_empty() {
        return Ok(());
    }
    let Some(standing) = standing(mod_root) else {
        return Ok(());
    };
    let parts = mod_parts(mod_root).parts;
    let mut off: BTreeSet<String> = parts
        .iter()
        .filter(|part| part.fixed.is_none() && wanted.contains(&part.file))
        .map(|part| part.file.clone())
        .collect();
    // One whose user stays on stays on with it.
    loop {
        let keep: Vec<String> = parts
            .iter()
            .filter(|part| off.contains(&part.file))
            .filter(|part| part.used_by.iter().any(|user| !off.contains(user)))
            .map(|part| part.file.clone())
            .collect();
        if keep.is_empty() {
            break;
        }
        for file in keep {
            off.remove(&file);
        }
    }
    write(&standing, &off)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn names(adds: &Adds) -> Vec<&str> {
        adds.as_ref().unwrap().iter().map(String::as_str).collect()
    }

    #[test]
    fn a_row_is_added_under_its_key_and_changes_add_nothing() {
        let adds = sql_adds(
            "-- 'UNIT_IN_A_COMMENT'\n\
             UPDATE Units SET Combat = 10 WHERE Type = 'UNIT_WARRIOR';\n\
             DELETE FROM Unit_FreePromotions WHERE UnitType = 'UNIT_SCOUT';\n\
             INSERT INTO Units (Type, Class, Description) VALUES\n\
             \t('UNIT_NEW', 'UNITCLASS_WARRIOR', 'TXT_KEY_UNIT_NEW'),\n\
             \t('UNIT_OTHER', 'UNITCLASS_SCOUT', 'It''s, (well) text');\n\
             INSERT INTO Unit_FreePromotions (UnitType, PromotionType)\n\
             VALUES ('UNIT_WARRIOR', 'PROMOTION_SHOCK_1');\n\
             INSERT OR REPLACE INTO Language_en_US (Tag, Text) VALUES ('TXT_KEY_UNIT_NEW', 'New');\n\
             REPLACE INTO Defines (Name, Value) VALUES ('A_DEFINE', 3);",
        );
        assert_eq!(
            names(&adds),
            ["a_define", "txt_key_unit_new", "unit_new", "unit_other"]
        );
    }

    #[test]
    fn a_row_copied_from_a_query_is_added_under_the_key_it_is_given() {
        let adds = sql_adds(
            "INSERT INTO Buildings (Type, BuildingClass, Cost)\n\
             SELECT 'BUILDING_NEW', BuildingClass, MAX(Cost, 10) FROM Buildings \
             WHERE Type = 'BUILDING_MINT'\n\
             UNION ALL SELECT 'BUILDING_TWO' AS Type, 'BUILDINGCLASS_MINT', 5;\n\
             INSERT INTO Building_YieldChanges (BuildingType, YieldType, Yield)\n\
             SELECT a.Type, 'YIELD_GOLD', 2 FROM Buildings a;",
        );
        assert_eq!(names(&adds), ["building_new", "building_two"]);
    }

    #[test]
    fn scratch_tables_are_the_files_and_a_kept_table_is_added() {
        let adds = sql_adds(
            "CREATE TEMP TABLE Helper (YieldType TEXT, Yield INTEGER);\n\
             INSERT INTO Helper VALUES ('YIELD_GOLD', 2), ('YIELD_CULTURE', 1);\n\
             UPDATE Units SET Combat = (SELECT Yield FROM Helper);\n\
             DROP TABLE Helper;\n\
             CREATE TABLE IF NOT EXISTS Kept_Table (Type TEXT);\n\
             ALTER TABLE Units ADD COLUMN NewColumn INTEGER DEFAULT 0;",
        );
        assert_eq!(names(&adds), ["kept_table", "newcolumn"]);
    }

    #[test]
    fn what_cannot_be_read_off_the_text_is_said_so() {
        for sql in [
            "INSERT INTO Units (Type, Class) SELECT 'UNIT_' || Suffix, Class FROM Other;",
            "INSERT INTO Units (Type, Class) SELECT Type, Class FROM Units_Copy;",
            "INSERT INTO Units SELECT * FROM Units_Copy;",
            "CREATE TRIGGER OnNew AFTER INSERT ON Units BEGIN UPDATE Units SET Cost = 1; END;",
            "WITH x AS (SELECT 1) INSERT INTO Units (Type) SELECT 'U' FROM x;",
        ] {
            assert!(sql_adds(sql).is_err(), "{sql}");
        }
        // Every word of a row without column names may be its key.
        assert_eq!(
            names(&sql_adds("INSERT INTO Things VALUES ('THING_A', 'USED_B', 3);")),
            ["thing_a", "used_b"]
        );
    }

    #[test]
    fn database_xml_adds_its_rows_and_tables() {
        let adds = xml_adds(
            "<?xml version=\"1.0\"?>\n<GameData>\n\
             <Table name=\"New_Table\"><Column name=\"Type\" type=\"text\"/></Table>\n\
             <Units>\n\
             <Row><Type>UNIT_NEW</Type><Class>UNITCLASS_WARRIOR</Class></Row>\n\
             <Update><Where Type=\"UNIT_WARRIOR\"/><Set Combat=\"9\"/></Update>\n\
             <!-- <Row><Type>UNIT_COMMENTED</Type></Row> -->\n\
             </Units>\n\
             <Language_en_US><Row Tag=\"TXT_KEY_NEW\"><Text>New thing</Text></Row></Language_en_US>\n\
             </GameData>",
        );
        assert_eq!(names(&adds), ["new_table", "txt_key_new", "unit_new"]);
        assert!(xml_adds("<Context><Label/></Context>").is_err());
    }

    const MODINFO: &str = "\u{feff}<?xml version=\"1.0\" encoding=\"utf-8\"?>\r\n\
        <Mod id=\"aaaaaaaa-0000-0000-0000-000000000001\" version=\"3\">\r\n\
        \t<Actions>\r\n\
        \t\t<OnModActivated>\r\n\
        \t\t\t<UpdateDatabase>A.sql</UpdateDatabase>\r\n\
        \t\t\t<!-- <UpdateDatabase>Old.sql</UpdateDatabase> -->\r\n\
        \t\t\t<UpdateDatabase>Sub/B &amp; C.sql</UpdateDatabase>\r\n\
        \t\t\t<UpdateDatabase>D.sql</UpdateDatabase><UpdateDatabase>E.sql</UpdateDatabase>\r\n\
        \t\t</OnModActivated>\r\n\
        \t</Actions>\r\n\
        </Mod>\r\n";

    #[test]
    fn a_line_is_taken_out_whole_and_nothing_else_changes() {
        assert_eq!(entries(MODINFO), ["A.sql", "Sub/B & C.sql", "D.sql", "E.sql"]);
        let off = BTreeSet::from(["Sub/B & C.sql".to_owned(), "E.sql".to_owned()]);
        let without = without_actions(MODINFO, &off);
        assert_eq!(entries(&without), ["A.sql", "D.sql"]);
        assert_eq!(
            without,
            MODINFO
                .replace("\t\t\t<UpdateDatabase>Sub/B &amp; C.sql</UpdateDatabase>\r\n", "")
                .replace("<UpdateDatabase>E.sql</UpdateDatabase>", "")
        );
        assert_eq!(without_actions(MODINFO, &BTreeSet::new()), MODINFO);
    }
}
