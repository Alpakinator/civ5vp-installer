//! Whether a mod's copy of a Vox Populi Lua file still does what the rest of Vox Populi needs
//! of that file (ADR-0049).
//!
//! The game finds a Lua file by its name and uses one copy, so a mod can put its own
//! `MapGenerator.lua` in the place of Vox Populi's. Mostly that is what the mod is for. It
//! breaks the game when Vox Populi's other files call something the copy lacks, or use what a
//! function returns that the copy has written to return nothing: Mapscript Compendium's
//! `Shuffle` did, and maps started with no players on them (a player's report, 2026-12-25).
//!
//! The files are read, never run. What is read is only what the two questions need, and where a
//! file leaves room for doubt - a local of the same name, a test for the function before the
//! call - nothing is said: a warning about a mod that works is worse than none.

use std::collections::{BTreeMap, BTreeSet};

/// What one Lua file defines, calls and includes, as far as the two questions go.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LuaFacts {
    /// Global functions by path (`Shuffle`, `AssignStartingPlots.Create` - a method's `:` as a
    /// `.`), and whether they return a value anywhere.
    functions: BTreeMap<String, bool>,
    /// Globals given something other than a function written there: defined, but unknown.
    assigned: BTreeSet<String>,
    /// Global functions called, and whether some call uses the result.
    calls: BTreeMap<String, bool>,
    /// Globals the file tests for before it relies on them.
    tested: BTreeSet<String>,
    /// The files it includes, in lower case with `.lua`.
    includes: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    /// A name or a keyword.
    Word(String),
    Text(String),
    Number,
    Symbol(char),
}

impl Token {
    fn is(&self, word: &str) -> bool {
        matches!(self, Self::Word(own) if own == word)
    }

    fn is_symbol(&self, symbol: char) -> bool {
        matches!(self, Self::Symbol(own) if *own == symbol)
    }

    fn name(&self) -> Option<&str> {
        const KEYWORDS: [&str; 21] = [
            "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in",
            "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
        ];
        match self {
            Self::Word(word) if !KEYWORDS.contains(&word.as_str()) => Some(word),
            _ => None,
        }
    }
}

/// The end of a long bracket (`[[`, `[==[`) that opens at `at`, and its text.
fn long_bracket(chars: &[char], at: usize) -> Option<(usize, String)> {
    let mut open = at + 1;
    while chars.get(open) == Some(&'=') {
        open += 1;
    }
    if chars.get(at) != Some(&'[') || chars.get(open) != Some(&'[') {
        return None;
    }
    let level = open - at - 1;
    let start = open + 1;
    let mut end = start;
    while end < chars.len() {
        if chars[end] == ']'
            && (1..=level).all(|step| chars.get(end + step) == Some(&'='))
            && chars.get(end + level + 1) == Some(&']')
        {
            return Some((end + level + 2, chars[start..end].iter().collect()));
        }
        end += 1;
    }
    Some((chars.len(), String::new()))
}

/// Comparisons come out as one symbol that is not `=`, and `..` and `...` as one that is not
/// `.`, so neither reads as an assignment or a path.
fn tokens(lua: &str) -> Vec<Token> {
    let chars: Vec<char> = lua.chars().collect();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        if c == '-' && next == Some('-') {
            at = match long_bracket(&chars, at + 2) {
                Some((end, _)) => end,
                None => (at..chars.len())
                    .find(|&end| chars[end] == '\n')
                    .unwrap_or(chars.len()),
            };
        } else if c.is_alphabetic() || c == '_' {
            let end = (at..chars.len())
                .find(|&end| !(chars[end].is_alphanumeric() || chars[end] == '_'))
                .unwrap_or(chars.len());
            found.push(Token::Word(chars[at..end].iter().collect()));
            at = end;
        } else if c.is_ascii_digit() {
            at = (at..chars.len())
                .find(|&end| !(chars[end].is_alphanumeric() || chars[end] == '.'))
                .unwrap_or(chars.len());
            found.push(Token::Number);
        } else if c == '"' || c == '\'' {
            let mut end = at + 1;
            while end < chars.len() && chars[end] != c {
                end += if chars[end] == '\\' { 2 } else { 1 };
            }
            let end = end.min(chars.len());
            found.push(Token::Text(chars[at + 1..end].iter().collect()));
            at = end + 1;
        } else if let Some((end, text)) = long_bracket(&chars, at) {
            found.push(Token::Text(text));
            at = end;
        } else if matches!(c, '=' | '~' | '<' | '>') && next == Some('=') {
            found.push(Token::Symbol('~'));
            at += 2;
        } else if c == '.' && next == Some('.') {
            found.push(Token::Symbol('&'));
            at += if chars.get(at + 2) == Some(&'.') { 3 } else { 2 };
        } else {
            if !c.is_whitespace() && c != '\u{feff}' {
                found.push(Token::Symbol(c));
            }
            at += 1;
        }
    }
    found
}

/// The path of names that starts at `at` - `A`, `A.B`, `A:B` - and the token after it.
fn path_at(tokens: &[Token], at: usize) -> Option<(Vec<&str>, usize)> {
    let mut path = vec![tokens.get(at)?.name()?];
    let mut end = at + 1;
    while tokens
        .get(end)
        .is_some_and(|token| token.is_symbol('.') || token.is_symbol(':'))
    {
        let Some(name) = tokens.get(end + 1).and_then(Token::name) else {
            break;
        };
        path.push(name);
        end += 2;
    }
    Some((path, end))
}

/// The names declared local anywhere in the file: `local a, b`, `local function a`, a loop's
/// and a function's own. By file and not by scope, which can only leave something unsaid.
fn locals(tokens: &[Token]) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut names_from = |mut at: usize| {
        while let Some(name) = tokens.get(at).and_then(Token::name) {
            found.insert(name);
            if !tokens.get(at + 1).is_some_and(|token| token.is_symbol(',')) {
                break;
            }
            at += 2;
        }
    };
    for (at, token) in tokens.iter().enumerate() {
        if token.is("local") {
            let function = tokens.get(at + 1).is_some_and(|next| next.is("function"));
            names_from(at + 1 + usize::from(function));
        } else if token.is("for") {
            names_from(at + 1);
        } else if token.is("function") {
            let open = path_at(tokens, at + 1).map_or(at + 1, |(_, end)| end);
            names_from(open + 1);
        }
    }
    found
}

impl LuaFacts {
    pub(crate) fn of(lua: &str) -> Self {
        let tokens = tokens(lua);
        let locals = locals(&tokens);
        // `database = AssignStartingPlots.Create()`: its methods are AssignStartingPlots'.
        let mut made_by: BTreeMap<&str, &str> = BTreeMap::new();
        for at in 0..tokens.len() {
            if let (Some(name), Some(equals)) = (tokens[at].name(), tokens.get(at + 1))
                && equals.is_symbol('=')
                && let Some((path, end)) = path_at(&tokens, at + 2)
                && let [table, "Create"] = path[..]
                && tokens.get(end).is_some_and(|token| token.is_symbol('('))
            {
                made_by.insert(name, table);
            }
        }
        let global = |path: &[&str]| -> Option<String> {
            let (root, rest) = path.split_first()?;
            let root = match made_by.get(root) {
                Some(table) if !rest.is_empty() => table,
                _ => root,
            };
            (!locals.contains(root)).then(|| {
                let mut whole = vec![*root];
                whole.extend(rest);
                whole.join(".")
            })
        };

        let mut facts = Self::default();
        // The blocks open here; a function's holds its name, where it is a global's.
        let mut blocks: Vec<Option<Option<String>>> = Vec::new();
        let mut braces = 0_usize;
        let mut pending: Option<String> = None;
        let mut at = 0;
        while at < tokens.len() {
            let token = &tokens[at];
            let before = at.checked_sub(1).map(|before| &tokens[before]);
            if token.is_symbol('{') {
                braces += 1;
            } else if token.is_symbol('}') {
                braces = braces.saturating_sub(1);
            } else if token.is("function") {
                let mut name = pending.take();
                if let Some((path, end)) = path_at(&tokens, at + 1) {
                    name = global(&path);
                    at = end - 1;
                }
                if let Some(name) = &name {
                    facts.functions.insert(name.clone(), false);
                }
                blocks.push(Some(name));
            } else if token.is("do") || token.is("if") || token.is("repeat") {
                blocks.push(None);
            } else if token.is("end") || token.is("until") {
                blocks.pop();
            } else if token.is("return") {
                let nothing = tokens.get(at + 1).is_none_or(|next| {
                    next.is_symbol(';')
                        || ["end", "else", "elseif", "until"]
                            .iter()
                            .any(|word| next.is(word))
                });
                if !nothing
                    && let Some(Some(name)) = blocks.iter().rev().flatten().next()
                {
                    facts.functions.insert(name.clone(), true);
                }
            } else if let Some((path, end)) = path_at(&tokens, at) {
                let after = tokens.get(end);
                let called = after.is_some_and(|token| token.is_symbol('('));
                // `a().b(` goes on from a result, not from a global.
                let goes_on = before
                    .is_some_and(|token| token.is_symbol('.') || token.is_symbol(':'));
                if path == ["include"] {
                    let file = tokens[end..]
                        .iter()
                        .take(2)
                        .find_map(|token| match token {
                            Token::Text(file) => Some(file),
                            _ => None,
                        });
                    if let Some(file) = file {
                        let file = file.trim().to_lowercase();
                        facts.includes.insert(if file.ends_with(".lua") {
                            file
                        } else {
                            format!("{file}.lua")
                        });
                    }
                } else if !goes_on && let Some(name) = global(&path) {
                    if called {
                        let used = before.is_some_and(|token| match token {
                            Token::Symbol(symbol) => !matches!(symbol, ')' | ']' | '}' | ';'),
                            _ => ["return", "in", "and", "or", "not", "if", "elseif", "while", "until"]
                                .iter()
                                .any(|word| token.is(word)),
                        });
                        *facts.calls.entry(name).or_default() |= used;
                    } else if after.is_some_and(|token| token.is_symbol('=')) && braces == 0 {
                        if tokens.get(end + 1).is_some_and(|token| token.is("function")) {
                            pending = Some(name);
                        } else {
                            facts.assigned.insert(name);
                        }
                    } else if before.is_some_and(|token| {
                        ["if", "elseif", "and", "or", "not"].iter().any(|word| token.is(word))
                    }) {
                        facts.tested.insert(name);
                    }
                }
                at = end - 1;
            }
            at += 1;
        }
        facts
    }

    fn defines(&self, name: &str) -> bool {
        self.functions.contains_key(name) || self.assigned.contains(name)
    }

    /// A call of `name` the file relies on, and whether it uses the result.
    fn needs(&self, name: &str) -> Option<bool> {
        if self.tested.contains(name) {
            return None;
        }
        self.calls.get(name).copied()
    }
}

/// One Lua file of what goes into the game together.
#[derive(Clone, Copy)]
pub(crate) struct LuaFile<'a> {
    /// The mod it is in, as the player knows it.
    pub(crate) owner: &'a str,
    pub(crate) managed: bool,
    /// Its bare name in lower case.
    pub(crate) name: &'a str,
    /// The same as it is spelled.
    pub(crate) spelled: &'a str,
    pub(crate) facts: &'a LuaFacts,
}

/// What a mod's copy of a file does not do that Vox Populi's other files need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unmet<'a> {
    /// The mod whose copy it is.
    pub(crate) owner: &'a str,
    /// The file it replaces.
    pub(crate) file: &'a str,
    /// The function.
    pub(crate) function: &'a str,
    /// The copy has it, but it returns nothing; otherwise the copy lacks it.
    pub(crate) returns_nothing: bool,
    /// One of Vox Populi's files that need it.
    pub(crate) needed_by: &'a str,
}

/// What is `unmet` of one mod, said to the player after the mod's name.
pub(crate) fn note(unmet: &[&Unmet<'_>]) -> String {
    /// The files that make a new map: without one of them the game starts all the same, with
    /// nobody on the map.
    const MAKES_THE_MAP: [&str; 6] = [
        "assignstartingplots.lua",
        "featuregenerator.lua",
        "mapgenerator.lua",
        "mapmakerutilities.lua",
        "naturalwonderscustommethods.lua",
        "terraingenerator.lua",
    ];
    let files: Vec<&str> = unmet.iter().map(|one| one.file).collect();
    let copies = if files.len() == 1 {
        "a copy that does"
    } else {
        "copies that do"
    };
    let reasons: Vec<String> = unmet
        .iter()
        .map(|one| {
            let why = if one.returns_nothing {
                "returns nothing in it"
            } else {
                "is missing from it"
            };
            format!("{}, which {} needs, {why}", one.function, one.needed_by)
        })
        .collect();
    let breaks = if files
        .iter()
        .any(|file| MAKES_THE_MAP.contains(&file.to_lowercase().as_str()))
    {
        "New games on some maps can start with no players and end at once"
    } else {
        "Parts of the game that use that can stop working"
    };
    format!(
        "it replaces Vox Populi's {} with {copies} not fit this version: {}. {breaks}.",
        crate::modpack::named_list(&files, files.len()),
        reasons.join("; "),
    )
}

/// Everything unmet among `files`, which come in the order the game takes them: of two with
/// one name, the later is used. One for each file replaced, since one is enough to break it.
pub(crate) fn unmet<'a>(files: &[LuaFile<'a>]) -> Vec<Unmet<'a>> {
    let mut used: BTreeMap<&str, LuaFile<'a>> = BTreeMap::new();
    let mut replaced: BTreeMap<&str, LuaFile<'a>> = BTreeMap::new();
    for file in files {
        if let Some(earlier) = used.insert(file.name, *file)
            && earlier.managed
        {
            replaced.insert(file.name, earlier);
        }
    }
    let theirs: Vec<LuaFile<'a>> = used.values().filter(|file| file.managed).copied().collect();
    let mut found = Vec::new();
    for (name, original) in &replaced {
        let Some(copy) = used.get(name).filter(|copy| !copy.managed) else {
            continue;
        };
        // A function Vox Populi always returns something from, wherever it defines it, that the
        // copy defines again to return nothing: the later definition is the one called.
        let silenced = copy.facts.functions.iter().filter_map(|(function, returns)| {
            let mut own = theirs
                .iter()
                .chain([original])
                .filter_map(|file| file.facts.functions.get(function))
                .peekable();
            (!returns && own.peek().is_some() && own.all(|returns| *returns))
                .then_some((function.as_str(), true))
        });
        let lacking = original
            .facts
            .functions
            .keys()
            .filter(|function| !used.values().any(|file| file.facts.defines(function)))
            .map(|function| (function.as_str(), false));
        found.extend(silenced.chain(lacking).find_map(|(function, returns_nothing)| {
            let needed_by = theirs.iter().find(|file| {
                file.facts
                    .needs(function)
                    .is_some_and(|result_used| result_used || !returns_nothing)
                    && loaded_together(&used, name, file.name)
            })?;
            Some(Unmet {
                owner: copy.owner,
                file: original.spelled,
                function,
                returns_nothing,
                needed_by: needed_by.spelled,
            })
        }));
    }
    found
}

/// Whether some file brings both into one Lua state: by including them, directly or through
/// another, or by being one of them.
fn loaded_together(used: &BTreeMap<&str, LuaFile<'_>>, one: &str, other: &str) -> bool {
    used.keys().any(|start| {
        let mut reached = BTreeSet::from([*start]);
        let mut next = vec![*start];
        while let Some(name) = next.pop() {
            for include in used.get(name).iter().flat_map(|file| &file.facts.includes) {
                if reached.insert(include) {
                    next.push(include);
                }
            }
        }
        reached.contains(one) && reached.contains(other)
    })
}
