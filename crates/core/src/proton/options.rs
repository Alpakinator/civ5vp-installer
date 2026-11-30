//! Civilization V's Steam launch options, edited the way a player would edit them by hand
//! (ADR-0024).
//!
//! Steam runs the options through a shell with `%command%` replaced by the game's command, and
//! without `%command%` it appends them to the game's own arguments. So a variable the game must
//! start with goes in front of the command that runs `%command%` - not straight before
//! `%command%`, which in `gamemoderun %command%` would make it `gamemoderun`'s first argument,
//! and not at the very start, which in `W=…; $W %command%` would only set a shell variable.
//! Everything else in the line is kept byte for byte: a player's own wrapper, other variables,
//! game arguments.
//!
//! Wine's DLL overrides are one variable holding a list (`WINEDLLOVERRIDES="quartz=n,b;…"`), so
//! an override is merged into the list a player already has rather than replacing it. A line
//! that sets one of these variables somewhere the installer cannot safely edit - in an `export`,
//! or for another command - is refused, not guessed at.

/// What the game must start with: environment variables, and Wine DLL overrides (DLL, mode).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Additions<'a> {
    pub variables: &'a [(&'a str, &'a str)],
    pub overrides: &'a [(&'a str, &'a str)],
}

const OVERRIDES: &str = "WINEDLLOVERRIDES";
const COMMAND: &str = "%command%";

/// Why a line cannot be edited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EditRefused {
    /// A quote is never closed: the shell would not run this line either.
    UnclosedQuote,
    /// The variable is set somewhere other than in front of the game's command.
    SetElsewhere(String),
    /// The line is a shell script - an `if`, a `$( )`, a subshell - not a command with
    /// variables in front of it. Says what was found.
    Script(String),
}

/// `options` with everything in `add`.
pub(crate) fn with(options: &str, add: &Additions<'_>) -> Result<String, EditRefused> {
    let base = if options.trim().is_empty() {
        COMMAND.to_string()
    } else if find_command(options)?.is_none() {
        // Without `%command%` Steam passes the options to the game as arguments; this says the same.
        format!("{COMMAND} {}", options.trim())
    } else {
        options.to_string()
    };
    let line = Line::read(&base, add)?;
    let mut edits = Vec::new();
    let mut inserted = String::new();
    for (name, value) in add.variables {
        match line.assignment(name) {
            Some(existing) if existing.value == *value => {}
            Some(existing) => edits.push((existing.start, existing.end, assign(name, value))),
            None => inserted.push_str(&format!("{} ", assign(name, value))),
        }
    }
    if !add.overrides.is_empty() {
        match line.assignment(OVERRIDES) {
            Some(existing) => {
                let merged = merge_overrides(&existing.value, add.overrides);
                if merged != existing.value {
                    edits.push((existing.start, existing.end, assign(OVERRIDES, &merged)));
                }
            }
            None => {
                let list = merge_overrides("", add.overrides);
                inserted.push_str(&format!("{} ", assign(OVERRIDES, &list)));
            }
        }
    }
    if !inserted.is_empty() {
        edits.push((line.command_start, line.command_start, inserted));
    }
    Ok(apply(&base, edits))
}

/// `options` with what `add` put there taken out again: a variable only where it still has the
/// value `add` gives it, an override only where it still has that mode. A line left with only
/// `%command%` becomes empty, which is what Steam holds for "no launch options".
pub(crate) fn without(options: &str, add: &Additions<'_>) -> Result<String, EditRefused> {
    if find_command(options)?.is_none() {
        return Ok(options.to_string());
    }
    let line = Line::read(options, add)?;
    let mut edits = Vec::new();
    for (name, value) in add.variables {
        if let Some(existing) = line.assignment(name).filter(|found| found.value == *value) {
            edits.push((existing.start, existing.end_with_space, String::new()));
        }
    }
    if let Some(existing) = line.assignment(OVERRIDES) {
        let remaining = remove_overrides(&existing.value, add.overrides);
        if remaining.is_empty() {
            edits.push((existing.start, existing.end_with_space, String::new()));
        } else if remaining != existing.value {
            edits.push((existing.start, existing.end, assign(OVERRIDES, &remaining)));
        }
    }
    let edited = apply(options, edits);
    Ok(if edited.trim() == COMMAND {
        String::new()
    } else {
        edited
    })
}

/// Whether the game starts with everything in `add`.
pub(crate) fn has(options: &str, add: &Additions<'_>) -> bool {
    let Ok(Some(_)) = find_command(options) else {
        return false;
    };
    let Ok(line) = Line::read(options, add) else {
        return false;
    };
    let variables = add.variables.iter().all(|(name, value)| {
        line.assignment(name)
            .is_some_and(|found| found.value == *value)
    });
    let overrides = add.overrides.is_empty()
        || line.assignment(OVERRIDES).is_some_and(|found| {
            add.overrides
                .iter()
                .all(|(dll, mode)| override_mode(&found.value, dll).as_deref() == Some(*mode))
        });
    variables && overrides
}

/// One `NAME=value` word in front of the game's command.
#[derive(Debug)]
struct Assignment {
    name: String,
    value: String,
    start: usize,
    end: usize,
    /// `end` and the blanks after it, so removing the word leaves no double space.
    end_with_space: usize,
}

/// The command that runs `%command%`, read as far as it needs to be.
struct Line {
    assignments: Vec<Assignment>,
    /// Where the command word itself starts, after the assignments.
    command_start: usize,
}

impl Line {
    fn read(text: &str, add: &Additions<'_>) -> Result<Self, EditRefused> {
        let Some(command_at) = find_command(text)? else {
            return Err(EditRefused::UnclosedQuote);
        };
        if let Some(what) = script_syntax(text)? {
            return Err(EditRefused::Script(what));
        }
        let start = segment_start(text, command_at);
        let mut assignments = Vec::new();
        let mut at = skip_blanks(text, start);
        let mut command_start = at;
        while at < text.len() {
            let (end, word) = read_word(text, at)?;
            let Some((name, value)) = split_assignment(&word) else {
                break;
            };
            let end_with_space = skip_blanks(text, end);
            assignments.push(Assignment {
                name: name.to_string(),
                value: value.to_string(),
                start: at,
                end,
                end_with_space,
            });
            at = end_with_space;
            command_start = at;
        }
        // A variable the edit touches must be set here and only here.
        let mut names: Vec<&str> = add.variables.iter().map(|(name, _)| *name).collect();
        if !add.overrides.is_empty() {
            names.push(OVERRIDES);
        }
        for name in names {
            let here = assignments
                .iter()
                .filter(|found| found.name == name)
                .count();
            let anywhere = text.match_indices(&format!("{name}=")).count();
            if here > 1 || anywhere > here {
                return Err(EditRefused::SetElsewhere(name.to_string()));
            }
        }
        Ok(Self {
            assignments,
            command_start,
        })
    }

    fn assignment(&self, name: &str) -> Option<&Assignment> {
        self.assignments.iter().find(|found| found.name == name)
    }
}

/// Where `%command%` stands outside any quotes, if it does; refused if a quote never closes.
fn find_command(text: &str) -> Result<Option<usize>, EditRefused> {
    let mut found = None;
    scan(text, |at, quoted| {
        if !quoted && found.is_none() && text[at..].starts_with(COMMAND) {
            found = Some(at);
        }
    })?;
    Ok(found)
}

/// The shell's own words: one of them as a word of its own, outside quotes, makes the line a
/// script.
const SHELL_WORDS: &[&str] = &[
    "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case", "esac",
    "function", "{", "}",
];

/// What makes `text` a shell script, if anything does: a command substitution, a subshell, or
/// one of the shell's own words, outside quotes. Where the game's command starts in such a
/// line is not something to guess at: variables put after an `if ...;` break the line, and
/// inside a `$( )` they never reach the game.
fn script_syntax(text: &str) -> Result<Option<String>, EditRefused> {
    let mut found: Option<String> = None;
    // The word being read, while every character of it so far stood outside quotes.
    let mut word = Some(String::new());
    let end_word = |word: &mut Option<String>, found: &mut Option<String>| {
        if let Some(word) = word.take()
            && found.is_none()
            && SHELL_WORDS.contains(&word.as_str())
        {
            *found = Some(word);
        }
        *word = Some(String::new());
    };
    scan(text, |index, quoted| {
        let Some(character) = text[index..].chars().next() else {
            return;
        };
        if quoted || matches!(character, '"' | '\'') {
            word = None;
            return;
        }
        match character {
            '`' | '(' | ')' if found.is_none() => found = Some(character.to_string()),
            ' ' | '\t' | '\n' | ';' | '|' | '&' => end_word(&mut word, &mut found),
            _ => {
                if let Some(word) = &mut word {
                    word.push(character);
                }
            }
        }
    })?;
    end_word(&mut word, &mut found);
    Ok(found)
}

/// Where the shell command holding byte `at` starts: after the last `;`, `|`, `&` or line end
/// outside quotes before it.
fn segment_start(text: &str, at: usize) -> usize {
    let mut start = 0;
    // The text was scanned once already, so its quotes close.
    let _ = scan(text, |index, quoted| {
        if index < at && !quoted && matches!(text.as_bytes()[index], b';' | b'|' | b'&' | b'\n') {
            start = index + 1;
        }
    });
    start
}

/// Call `visit` with each character's byte index and whether it is inside quotes or escaped.
fn scan(text: &str, mut visit: impl FnMut(usize, bool)) -> Result<(), EditRefused> {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, character) in text.char_indices() {
        if escaped {
            visit(index, true);
            escaped = false;
            continue;
        }
        match (quote, character) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), _) => {}
            (_, '\\') => escaped = true,
            (Some('"'), '"') => quote = None,
            (None, '"' | '\'') => quote = Some(character),
            _ => {}
        }
        visit(index, quote.is_some() || character == '\\');
    }
    if quote.is_some() {
        return Err(EditRefused::UnclosedQuote);
    }
    Ok(())
}

fn skip_blanks(text: &str, mut at: usize) -> usize {
    while at < text.len() && matches!(text.as_bytes()[at], b' ' | b'\t') {
        at += 1;
    }
    at
}

/// The shell word starting at `at`: where it ends, and its text with the quoting taken off.
fn read_word(text: &str, at: usize) -> Result<(usize, String), EditRefused> {
    let mut word = String::new();
    let mut quote: Option<char> = None;
    let mut characters = text[at..].char_indices().peekable();
    while let Some((offset, character)) = characters.next() {
        match (quote, character) {
            (None, ' ' | '\t' | '\n' | ';' | '|' | '&') => return Ok((at + offset, word)),
            (None, '"' | '\'') => quote = Some(character),
            (Some(open), _) if character == open => quote = None,
            (Some('\''), _) => word.push(character),
            (_, '\\') => {
                if let Some((_, next)) = characters.next() {
                    // Inside double quotes a backslash only escapes these.
                    if quote.is_some() && !matches!(next, '"' | '\\' | '$' | '`') {
                        word.push('\\');
                    }
                    word.push(next);
                }
            }
            _ => word.push(character),
        }
    }
    if quote.is_some() {
        return Err(EditRefused::UnclosedQuote);
    }
    Ok((text.len(), word))
}

/// `NAME=value` with a shell variable name.
fn split_assignment(word: &str) -> Option<(&str, &str)> {
    let (name, value) = word.split_once('=')?;
    let mut characters = name.chars();
    let first = characters.next()?;
    let valid = (first.is_ascii_alphabetic() || first == '_')
        && characters.all(|character| character.is_ascii_alphanumeric() || character == '_');
    valid.then_some((name, value))
}

/// `NAME=value`, the value quoted when the shell needs it to be.
fn assign(name: &str, value: &str) -> String {
    let plain = !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "_-./,:+@%".contains(character));
    if plain {
        return format!("{name}={value}");
    }
    let mut quoted = String::new();
    for character in value.chars() {
        if matches!(character, '"' | '\\' | '$' | '`') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    format!("{name}=\"{quoted}\"")
}

fn apply(text: &str, mut edits: Vec<(usize, usize, String)>) -> String {
    edits.sort_by_key(|(start, _, _)| std::cmp::Reverse(*start));
    let mut result = text.to_string();
    for (start, end, replacement) in edits {
        result.replace_range(start..end, &replacement);
    }
    result
}

/// The entries of an override list: (DLLs, mode). `quartz,msimg32=n,b` is one entry for two
/// DLLs. A mode may be empty - `dinput8=` disables the DLL - and that is not an entry without
/// a `=`, which has no mode and which Wine skips.
type Override = (Vec<String>, Option<String>);

fn entries(list: &str) -> Vec<Override> {
    list.split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            let (dlls, mode) = match entry.split_once('=') {
                Some((dlls, mode)) => (dlls, Some(mode.trim().to_string())),
                None => (entry, None),
            };
            let dlls = dlls
                .split(',')
                .map(|dll| dll.trim().to_string())
                .filter(|dll| !dll.is_empty())
                .collect();
            (dlls, mode)
        })
        .collect()
}

fn join(entries: &[Override]) -> String {
    entries
        .iter()
        .filter(|(dlls, _)| !dlls.is_empty())
        .map(|(dlls, mode)| match mode {
            Some(mode) => format!("{}={mode}", dlls.join(",")),
            None => dlls.join(","),
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// The mode the list gives `dll`; the last entry naming it wins, as in Wine.
fn override_mode(list: &str, dll: &str) -> Option<String> {
    entries(list)
        .into_iter()
        .rev()
        .find(|(dlls, mode)| {
            mode.is_some() && dlls.iter().any(|name| name.eq_ignore_ascii_case(dll))
        })
        .and_then(|(_, mode)| mode)
}

fn merge_overrides(list: &str, wanted: &[(&str, &str)]) -> String {
    let mut entries = entries(list);
    for (dll, mode) in wanted {
        if override_mode(&join(&entries), dll).as_deref() == Some(*mode) {
            continue;
        }
        for (dlls, _) in &mut entries {
            dlls.retain(|name| !name.eq_ignore_ascii_case(dll));
        }
        entries.push((vec![(*dll).to_string()], Some((*mode).to_string())));
    }
    join(&entries)
}

fn remove_overrides(list: &str, added: &[(&str, &str)]) -> String {
    let mut entries = entries(list);
    for (dll, mode) in added {
        for (dlls, entry_mode) in &mut entries {
            if entry_mode.as_deref() == Some(*mode) {
                dlls.retain(|name| !name.eq_ignore_ascii_case(dll));
            }
        }
    }
    join(&entries)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const FIX: Additions<'static> = Additions {
        variables: &[("PROTON_USE_WOW64", "1")],
        overrides: &[("msimg32", "n,b")],
    };
    const LINE: &str = "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\"msimg32=n,b\" %command%";

    /// `dll=` disables a DLL in Wine, and an entry without `=` is skipped: the `=` stays.
    #[test]
    fn a_disabled_dll_stays_disabled() {
        let line = "WINEDLLOVERRIDES=\"dinput8=\" %command%";
        let set_up = with(line, &FIX).unwrap();
        assert_eq!(
            set_up,
            "WINEDLLOVERRIDES=\"dinput8=;msimg32=n,b\" PROTON_USE_WOW64=1 %command%"
        );
        assert_eq!(without(&set_up, &FIX).unwrap(), line);
    }

    /// The variables go in front of a plain command. A line written as a shell script - an
    /// `if`, a `$( )`, a subshell - is not edited: put in the wrong place they would never
    /// reach the game, or break the line.
    #[test]
    fn a_line_written_as_a_script_is_refused() {
        for line in [
            "if [ -x /usr/bin/gamemoderun ]; then gamemoderun %command%; else %command%; fi",
            "FOO=$(echo a; echo b) %command%",
            "FOO=`date; id` %command%",
            "(cd /tmp; %command%)",
            "for i in 1; do %command%; done",
        ] {
            assert!(
                matches!(with(line, &FIX), Err(EditRefused::Script(_))),
                "{line}: {:?}",
                with(line, &FIX)
            );
            assert!(!has(line, &FIX));
        }
        // Words that only look like it are a command's own.
        for line in ["gamemoderun %command% -done", "env IF=1 %command%"] {
            assert!(with(line, &FIX).is_ok(), "{line}");
        }
    }

    #[test]
    fn empty_options_get_the_variables_and_the_command() {
        assert_eq!(with("", &FIX).unwrap(), LINE);
        assert!(has(LINE, &FIX));
        assert_eq!(without(LINE, &FIX).unwrap(), "");
    }

    #[test]
    fn game_arguments_without_the_command_stay_arguments() {
        assert_eq!(
            with("-dx11 -novideo", &FIX).unwrap(),
            format!("{LINE} -dx11 -novideo")
        );
    }

    #[test]
    fn a_wrapper_keeps_its_place_after_the_variables() {
        assert_eq!(
            with("gamemoderun %command% -dx11", &FIX).unwrap(),
            "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\"msimg32=n,b\" gamemoderun %command% -dx11"
        );
    }

    #[test]
    fn the_variables_go_in_front_of_the_command_that_runs_the_game() {
        let options = "W=/opt/wrap; [ -x \"$W\" ] || W=; DXVK_HUD=fps $W %command%";
        let edited = with(options, &FIX).unwrap();
        assert_eq!(
            edited,
            "W=/opt/wrap; [ -x \"$W\" ] || W=; DXVK_HUD=fps PROTON_USE_WOW64=1 \
             WINEDLLOVERRIDES=\"msimg32=n,b\" $W %command%"
        );
        assert_eq!(without(&edited, &FIX).unwrap(), options);
    }

    #[test]
    fn an_override_joins_the_list_already_there() {
        let options = "WINEDLLOVERRIDES=\"quartz=n,b\" %command%";
        let edited = with(options, &FIX).unwrap();
        assert_eq!(
            edited,
            "WINEDLLOVERRIDES=\"quartz=n,b;msimg32=n,b\" PROTON_USE_WOW64=1 %command%"
        );
        assert_eq!(without(&edited, &FIX).unwrap(), options);
    }

    #[test]
    fn what_is_already_right_is_left_as_written() {
        let options = "PROTON_USE_WOW64=1 WINEDLLOVERRIDES='quartz,msimg32=n,b' %command%";
        assert!(has(options, &FIX));
        assert_eq!(with(options, &FIX).unwrap(), options);
    }

    #[test]
    fn a_different_value_is_changed_in_place() {
        let options = "PROTON_USE_WOW64=0 WINEDLLOVERRIDES=\"msimg32=d;quartz=n,b\" %command%";
        assert!(!has(options, &FIX));
        assert_eq!(
            with(options, &FIX).unwrap(),
            "PROTON_USE_WOW64=1 WINEDLLOVERRIDES=\"quartz=n,b;msimg32=n,b\" %command%"
        );
    }

    #[test]
    fn a_variable_set_elsewhere_is_refused() {
        let options = "export WINEDLLOVERRIDES=quartz=n,b; %command%";
        assert_eq!(
            with(options, &FIX),
            Err(EditRefused::SetElsewhere("WINEDLLOVERRIDES".into()))
        );
        assert!(!has(options, &FIX));
    }

    #[test]
    fn an_unclosed_quote_is_refused() {
        assert_eq!(
            with("FOO=\"bar %command%", &FIX),
            Err(EditRefused::UnclosedQuote)
        );
    }

    #[test]
    fn the_players_own_value_is_not_removed() {
        let options = "PROTON_USE_WOW64=0 %command%";
        assert_eq!(without(options, &FIX).unwrap(), options);
    }
}
