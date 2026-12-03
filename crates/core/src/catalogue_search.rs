//! Searching the mods to download: forgiving, because a player types what they remember, not
//! what the mod is called.
//!
//! Ranked the way the Vox Populi Civilopedia ranks its search - the whole name, then a keyword,
//! then the start of the name, then anywhere in it, then every word somewhere - with what a
//! short list of mods can afford on top: a word's plural (`promotions`), the initials of a name
//! or keyword (`TSL` for True Start Locations), and a letter missed or swapped (`promtion`).
//! Case and accents never matter.

use crate::CatalogueMod;

/// The mods of `mods` that `query` finds, the best found first; for an empty query, none.
pub fn search_catalogue<'a>(
    mods: impl IntoIterator<Item = &'a CatalogueMod>,
    query: &str,
) -> Vec<&'a CatalogueMod> {
    let needle = fold(query);
    let words = words_of(&needle);
    if words.is_empty() {
        return Vec::new();
    }
    let needle = words.join(" ");
    let mut found: Vec<(u8, String, &CatalogueMod)> = mods
        .into_iter()
        .filter_map(|listed| {
            let name = words_of(&fold(&listed.name)).join(" ");
            rank(&needle, &words, &name, listed).map(|rank| (rank, name, listed))
        })
        .collect();
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    found.into_iter().map(|(_, _, listed)| listed).collect()
}

/// How well `listed` answers the query - `needle`, its `words` joined - the lower the better;
/// `None` when it does not. `name` is the mod's name, folded into words.
fn rank(needle: &str, words: &[String], name: &str, listed: &CatalogueMod) -> Option<u8> {
    let keywords: Vec<String> = listed
        .keywords
        .iter()
        .map(|keyword| words_of(&fold(keyword)).join(" "))
        .filter(|keyword| !keyword.is_empty())
        .collect();
    let starts_a_word =
        |text: &str| text.starts_with(needle) || text.contains(&format!(" {needle}"));
    if name == needle {
        return Some(0);
    }
    if keywords.iter().any(|keyword| keyword == needle) {
        return Some(1);
    }
    if starts_a_word(name) {
        return Some(2);
    }
    if keywords.iter().any(|keyword| starts_a_word(keyword)) {
        return Some(3);
    }
    if needle.chars().count() >= 3 && name.contains(needle) {
        return Some(4);
    }
    let initials = words.len() == 1 && needle.chars().count() >= 2;
    if initials && std::iter::once(name).chain(keywords.iter().map(String::as_str)).any(|text| {
        has_initials(text, needle)
    }) {
        return Some(5);
    }
    // Every word somewhere: the name's words, the keywords', the kinds', the authors'.
    let mut known: Vec<String> = words_of(name);
    for text in keywords.iter().chain(&listed.tags).chain(std::iter::once(&listed.by)) {
        known.extend(words_of(&fold(text)));
    }
    if words.iter().all(|word| known.iter().any(|candidate| close(word, candidate))) {
        return Some(6);
    }
    None
}

/// Does a run of `text`'s words begin with the letters of `letters`, one a word?
fn has_initials(text: &str, letters: &str) -> bool {
    let firsts: String = text.split(' ').filter_map(|word| word.chars().next()).collect();
    firsts.contains(letters)
}

/// Whether the query's `word` finds the mod's `candidate` word: the same, its start, the same
/// but for a plural, inside it when long enough to mean something, or a letter off.
fn close(word: &str, candidate: &str) -> bool {
    if candidate.starts_with(word) || stem(word) == stem(candidate) {
        return true;
    }
    let length = word.chars().count();
    if length >= 4 && candidate.contains(word) {
        return true;
    }
    // A typo: a letter missed, added, changed or swapped, in the word or in the start of the
    // candidate it was going to be (`promot` while typing `promotion`).
    // Not in a word of four letters or fewer: `tree` is not `true`.
    let allowed = match length {
        0..=4 => return false,
        5..=7 => 1,
        _ => 2,
    };
    let candidate: Vec<char> = candidate.chars().collect();
    let word: Vec<char> = word.chars().collect();
    let start = &candidate[..candidate.len().min(word.len() + 1)];
    distance(&word, &candidate) <= allowed
        || distance(&word, start) <= allowed
        || distance(&word, &start[..start.len().min(word.len())]) <= allowed
}

/// A word without the ending of its plural: `promotions`, `wonders`, `cities`.
fn stem(word: &str) -> String {
    if let Some(base) = word.strip_suffix("ies").filter(|base| base.chars().count() >= 2) {
        return format!("{base}y");
    }
    if ["ches", "shes", "sses", "xes"].iter().any(|ending| word.ends_with(ending)) {
        return word.trim_end_matches("es").to_owned();
    }
    match word.strip_suffix('s') {
        Some(base) if base.chars().count() >= 3 && !base.ends_with('s') => base.to_owned(),
        _ => word.to_owned(),
    }
}

/// The optimal string alignment distance: insertions, deletions, substitutions and swaps of
/// two neighbours, each one.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

/// The words of folded text: its runs of letters and digits.
fn words_of(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `text` in lower case, its accented Latin letters plain: what the player types and what a
/// name says compare alike.
fn fold(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
            'ř' => 'r',
            'ś' | 'š' => 's',
            'ť' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            other => other,
        })
        .collect()
}
