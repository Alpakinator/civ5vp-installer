//! Where Steam keeps a game's launch options: `userdata/<account>/config/localconfig.vdf`, at
//! `UserLocalConfigStore/Software/Valve/Steam/apps/<app>/LaunchOptions` (ADR-0024).
//!
//! The file is Steam's, so it is edited in place: one value replaced, or one key added, and
//! every other byte kept. Steam holds the file in memory while it runs and writes it back when
//! it exits, so it is only ever written while Steam is closed.

use std::path::{Path, PathBuf};

/// `SteamID64 - this` is the account number `userdata` is named by.
const STEAM_ID64_BASE: u64 = 76_561_197_960_265_728;
const PATH: [&str; 5] = ["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"];
const KEY: &str = "LaunchOptions";

/// The `localconfig.vdf` of the account that last signed in to Steam at `steam_root`, chosen
/// among the folders in `userdata` that have one: the account `config/loginusers.vdf` names
/// (marked `MostRecent`, or with the latest `timestamp`) when its folder has the file, and
/// otherwise the account with the file Steam wrote last, as it writes it for the account signed
/// in. A player's `userdata` held 16 account folders, one of them with a `localconfig.vdf`, and
/// a `loginusers.vdf` that marks none. 2.1.9 took the account `loginusers.vdf` names whenever
/// it has a folder, so a timestamp naming one of the other 15 ended in "Could not read
/// …/localconfig.vdf". An error is a sentence for the player.
pub(crate) fn of_the_current_account(steam_root: &Path) -> Result<PathBuf, String> {
    let userdata = steam_root.join("userdata");
    let accounts: Vec<String> = std::fs::read_dir(&userdata)
        .map_err(|error| format!("Could not read {}: {error}.", userdata.display()))?
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .filter(|name| name != "0" && name.bytes().all(|byte| byte.is_ascii_digit()))
        .collect();
    let settings = |account: &str| userdata.join(account).join("config/localconfig.vdf");
    let with_settings: Vec<&String> = accounts
        .iter()
        .filter(|account| settings(account).is_file())
        .collect();
    let recent = std::fs::read_to_string(steam_root.join("config/loginusers.vdf"))
        .ok()
        .and_then(|text| most_recent_account(&text));
    let account = match recent {
        Some(account) if with_settings.contains(&&account) => account,
        _ => with_settings
            .iter()
            .map(|account| {
                let written = std::fs::metadata(settings(account)).and_then(|m| m.modified());
                (written.ok(), *account)
            })
            .max()
            .map(|(_, account)| account.clone())
            .ok_or_else(|| none_with_settings(&userdata, accounts.len()))?,
    };
    Ok(settings(&account))
}

/// Why no account in `userdata` has its settings, and what makes Steam write them: it holds them
/// in memory and writes them when it closes (ADR-0024).
fn none_with_settings(userdata: &Path, accounts: usize) -> String {
    let held = match accounts {
        0 => "0 Steam accounts".to_owned(),
        1 => "1 Steam account, which has no Steam settings yet (config/localconfig.vdf)".to_owned(),
        count => format!(
            "{count} Steam accounts, none of them with Steam settings yet (config/localconfig.vdf)"
        ),
    };
    format!(
        "{} holds {held}. Open Steam and sign in, then close Steam: it writes the settings as it \
         closes.",
        userdata.display()
    )
}

/// The account number of the user `loginusers.vdf` names as the last signed in: the one marked
/// `MostRecent`, which older Steam clients write, or else the one with the latest `timestamp`,
/// all the client of 2026-12 writes (seen here and on a player's CachyOS, where `userdata`
/// held 16 accounts and nothing chose among them).
fn most_recent_account(text: &str) -> Option<String> {
    let tokens = tokenize(text);
    let mut depth = 0usize;
    let mut user: Option<&str> = None;
    let mut latest: Option<(u64, &str)> = None;
    let mut index = 0;
    let account = |user: &str| -> Option<String> {
        let id: u64 = user.parse().ok()?;
        Some(id.checked_sub(STEAM_ID64_BASE)?.to_string())
    };
    while index < tokens.len() {
        match &tokens[index].kind {
            Kind::Open => depth += 1,
            Kind::Close => depth = depth.saturating_sub(1),
            Kind::Text(key) => match tokens.get(index + 1).map(|next| &next.kind) {
                Some(Kind::Open) => {
                    if depth == 1 {
                        user = Some(key);
                    }
                }
                Some(Kind::Text(value)) => {
                    if depth == 2 && key.eq_ignore_ascii_case("MostRecent") && value == "1" {
                        return account(user?);
                    }
                    if depth == 2
                        && key.eq_ignore_ascii_case("timestamp")
                        && let (Some(user), Ok(at)) = (user, value.parse::<u64>())
                        && latest.is_none_or(|(before, _)| at > before)
                    {
                        latest = Some((at, user));
                    }
                    index += 1;
                }
                _ => {}
            },
        }
        index += 1;
    }
    account(latest?.1)
}

/// The launch options `text` holds for `app`; empty when it holds none.
pub(crate) fn launch_options(text: &str, app: &str) -> String {
    let tokens = tokenize(text);
    match find(&tokens, app) {
        Found::Value(index) => match &tokens[index].kind {
            Kind::Text(value) => value.clone(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

/// The compatibility tool Steam runs `app` with, from Steam's `config/config.vdf`:
/// `InstallConfigStore/Software/Valve/Steam/CompatToolMapping/<app>/name` - `proton_11`,
/// `proton_experimental`, `GE-Proton10-25`. `None` when the app has no entry, or an empty name:
/// Steam then runs a game with a version of its own for Linux - Civilization V has one - as it
/// is.
pub(crate) fn compat_tool(text: &str, app: &str) -> Option<String> {
    let path = [
        "InstallConfigStore",
        "Software",
        "Valve",
        "Steam",
        "CompatToolMapping",
        app,
    ];
    let tokens = tokenize(text);
    let mut at: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index].kind {
            Kind::Open => at.push(pending.take().unwrap_or_default()),
            Kind::Close => {
                at.pop();
            }
            Kind::Text(key) => {
                if tokens.get(index + 1).is_some_and(|next| next.kind == Kind::Open) {
                    pending = Some(key.clone());
                } else {
                    if at.len() == path.len()
                        && under(&at, &path)
                        && key.eq_ignore_ascii_case("name")
                        && let Some(Kind::Text(value)) =
                            tokens.get(index + 1).map(|next| &next.kind)
                    {
                        return Some(value.clone()).filter(|name| !name.is_empty());
                    }
                    index += 1;
                }
            }
        }
        index += 1;
    }
    None
}

/// `text` with `app`'s launch options set to `options`; `None` when `text` is not a
/// `localconfig.vdf` (it has no `UserLocalConfigStore/Software/Valve/Steam` block).
pub(crate) fn with_launch_options(text: &str, app: &str, options: &str) -> Option<String> {
    let tokens = tokenize(text);
    let quoted = quote(options);
    let mut result = text.to_string();
    match find(&tokens, app) {
        Found::Value(index) => {
            result.replace_range(tokens[index].start..tokens[index].end, &quoted);
        }
        Found::Block { close, depth } => {
            let indent = "\t".repeat(depth);
            let at = line_start(text, tokens[close].start);
            result.insert_str(at, &format!("{indent}\"{KEY}\"\t\t{quoted}\n"));
        }
        Found::Apps { close, depth } => {
            let indent = "\t".repeat(depth);
            let inner = "\t".repeat(depth + 1);
            let at = line_start(text, tokens[close].start);
            result.insert_str(
                at,
                &format!("{indent}\"{app}\"\n{indent}{{\n{inner}\"{KEY}\"\t\t{quoted}\n{indent}}}\n"),
            );
        }
        Found::Nothing => return None,
    }
    Some(result)
}

enum Found {
    /// The token index of the `LaunchOptions` value.
    Value(usize),
    /// The app's block has no `LaunchOptions`: the index of its `}`, and the depth inside it.
    Block { close: usize, depth: usize },
    /// `apps` has no block for the app: the index of its `}`, and the depth inside it.
    Apps { close: usize, depth: usize },
    Nothing,
}

fn find(tokens: &[Token], app: &str) -> Found {
    let mut path: Vec<String> = Vec::new();
    let mut pending: Option<String> = None;
    let mut index = 0;
    while index < tokens.len() {
        match &tokens[index].kind {
            Kind::Open => path.push(pending.take().unwrap_or_default()),
            Kind::Close => {
                let inside_app = path.len() == PATH.len() + 1
                    && under(&path, &PATH)
                    && path.last().is_some_and(|name| name == app);
                if inside_app {
                    return Found::Block {
                        close: index,
                        depth: path.len(),
                    };
                }
                if path.len() == PATH.len() && under(&path, &PATH) {
                    return Found::Apps {
                        close: index,
                        depth: path.len(),
                    };
                }
                path.pop();
            }
            Kind::Text(key) => {
                if tokens.get(index + 1).is_some_and(|next| next.kind == Kind::Open) {
                    pending = Some(key.clone());
                } else {
                    let in_app = path.len() == PATH.len() + 1
                        && under(&path, &PATH)
                        && path.last().is_some_and(|name| name == app);
                    if in_app && key.eq_ignore_ascii_case(KEY) && index + 1 < tokens.len() {
                        return Found::Value(index + 1);
                    }
                    index += 1;
                }
            }
        }
        index += 1;
    }
    Found::Nothing
}

/// Whether `path` starts with `prefix`, compared as Steam compares keys: without case.
fn under(path: &[String], prefix: &[&str]) -> bool {
    path.len() >= prefix.len()
        && path
            .iter()
            .zip(prefix)
            .all(|(have, want)| have.eq_ignore_ascii_case(want))
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |newline| newline + 1)
}

/// A VDF string as Steam writes one: in double quotes, `"` and `\` escaped.
fn quote(value: &str) -> String {
    let mut quoted = String::from("\"");
    for character in value.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            '\n' => quoted.push_str("\\n"),
            '\t' => quoted.push_str("\\t"),
            _ => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

#[derive(Debug, PartialEq, Eq)]
enum Kind {
    Open,
    Close,
    Text(String),
}

/// A token and the bytes it spans, quotes included.
struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut characters = text.char_indices().peekable();
    while let Some((start, character)) = characters.next() {
        match character {
            '{' => tokens.push(Token {
                kind: Kind::Open,
                start,
                end: start + 1,
            }),
            '}' => tokens.push(Token {
                kind: Kind::Close,
                start,
                end: start + 1,
            }),
            '"' => {
                let mut value = String::new();
                let mut end = text.len();
                while let Some((at, character)) = characters.next() {
                    match character {
                        '"' => {
                            end = at + 1;
                            break;
                        }
                        '\\' => match characters.next() {
                            Some((_, 'n')) => value.push('\n'),
                            Some((_, 't')) => value.push('\t'),
                            Some((_, escaped)) => value.push(escaped),
                            None => break,
                        },
                        _ => value.push(character),
                    }
                }
                tokens.push(Token {
                    kind: Kind::Text(value),
                    start,
                    end,
                });
            }
            '/' if characters.peek().is_some_and(|(_, next)| *next == '/') => {
                for (_, character) in characters.by_ref() {
                    if character == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    tokens
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    const CONFIG: &str = "\"UserLocalConfigStore\"\n{\n\t\"Software\"\n\t{\n\t\t\"Valve\"\n\t\t{\n\t\t\t\"Steam\"\n\t\t\t{\n\t\t\t\t\"apps\"\n\t\t\t\t{\n\t\t\t\t\t\"8930\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LastPlayed\"\t\t\"1795993427\"\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"A=\\\"b c\\\" %command%\"\n\t\t\t\t\t}\n\t\t\t\t}\n\t\t\t}\n\t\t}\n\t}\n}\n";

    #[test]
    fn the_value_is_read_and_replaced_in_place() {
        assert_eq!(launch_options(CONFIG, "8930"), "A=\"b c\" %command%");
        let edited = with_launch_options(CONFIG, "8930", "B=\"x\" %command%").unwrap();
        assert_eq!(
            edited,
            CONFIG.replace("A=\\\"b c\\\" %command%", "B=\\\"x\\\" %command%")
        );
        assert_eq!(launch_options(&edited, "8930"), "B=\"x\" %command%");
    }

    #[test]
    fn a_missing_key_and_a_missing_app_are_added() {
        let without_key = CONFIG.replace("\t\t\t\t\t\t\"LaunchOptions\"\t\t\"A=\\\"b c\\\" %command%\"\n", "");
        let edited = with_launch_options(&without_key, "8930", "%command% -x").unwrap();
        assert_eq!(edited, CONFIG.replace("A=\\\"b c\\\" %command%", "%command% -x"));

        let edited = with_launch_options(CONFIG, "16830", "%command%").unwrap();
        assert_eq!(launch_options(&edited, "16830"), "%command%");
        assert_eq!(launch_options(&edited, "8930"), "A=\"b c\" %command%");
        assert!(edited.contains("\t\t\t\t\t\"16830\"\n\t\t\t\t\t{\n\t\t\t\t\t\t\"LaunchOptions\"\t\t\"%command%\"\n\t\t\t\t\t}\n\t\t\t\t}"));
    }

    #[test]
    fn another_file_is_not_written() {
        assert!(with_launch_options("\"libraryfolders\"\n{\n}\n", "8930", "x").is_none());
    }

    #[test]
    fn the_most_recent_user_names_the_account() {
        let users = "\"users\"\n{\n\t\"76561198099230165\"\n\t{\n\t\t\"AccountName\"\t\t\"a\"\n\t\t\"MostRecent\"\t\t\"1\"\n\t}\n\t\"76561197960265729\"\n\t{\n\t\t\"MostRecent\"\t\t\"0\"\n\t}\n}\n";
        assert_eq!(most_recent_account(users).as_deref(), Some("138964437"));
    }

    /// The Steam client of 2026-12 writes no `MostRecent`: the latest `timestamp` names the
    /// account.
    #[test]
    fn without_most_recent_the_latest_timestamp_names_the_account() {
        let users = "\"users\"\n{\n\t\"76561197960265729\"\n\t{\n\t\t\"AutoLogin\"\t\t\"0\"\n\t\t\"timestamp\"\t\t\"1700000000\"\n\t}\n\t\"76561198099230165\"\n\t{\n\t\t\"AutoLogin\"\t\t\"1\"\n\t\t\"timestamp\"\t\t\"1797753402\"\n\t}\n\t\"76561197960265730\"\n\t{\n\t\t\"timestamp\"\t\t\"1600000000\"\n\t}\n}\n";
        assert_eq!(most_recent_account(users).as_deref(), Some("138964437"));
        assert_eq!(most_recent_account("\"users\"\n{\n}\n"), None);
    }
}
