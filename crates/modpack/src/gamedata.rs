//! A small document tree for the GameData XML of the game, read as the game reads it.
//!
//! The applier in [`crate::apply`] wants to look at a file the way the game does - a root
//! element whose children are table operations - so this parses the whole file into a plain
//! tree first and keeps the streaming details of quick-xml out of the semantics code.
//!
//! The reader of the game takes much that is not XML, and a file it takes loads (ADR-0046,
//! measured with its loader, `Database::XMLSerializer::Load`, through civ5-headless `builddb`):
//! bytes that are not UTF-8, an `&` that starts no known entity, an end tag naming another
//! element, a file that ends with elements still open, a tag or comment cut off by the end of
//! the file, and anything after the first root element. So this reader takes them too. Where
//! the two would still part, [`parse`] says so, and the merge refuses the file rather than
//! saying the game leaves it out.

use std::borrow::Cow;

use quick_xml::Reader;
use quick_xml::errors::SyntaxError;
use quick_xml::events::{BytesStart, Event};

/// One XML element: name, attributes in document order, child elements in document order,
/// and its value: the text it starts with.
///
/// Leaf value elements (`<Cost>50</Cost>`) carry their value in `text`; container elements
/// ignore inter-child whitespace.
pub(crate) struct Element {
    pub(crate) name: String,
    pub(crate) attributes: Vec<(String, String)>,
    pub(crate) children: Vec<Element>,
    pub(crate) text: String,
}

impl Element {
    pub(crate) fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// What the game makes of a file with text before its root element: nothing, and no error.
    fn nothing() -> Self {
        Self {
            name: String::new(),
            attributes: Vec::new(),
            children: Vec::new(),
            text: String::new(),
        }
    }
}

/// An element being read, with what is known of its value so far.
struct Open {
    element: Element,
    /// Its first piece of text, as written, entities and all.
    raw_text: String,
    text: TextState,
}

/// Where an element stands with its value, the first piece of text in it. The game ends that
/// piece at a comment, a processing instruction, a CDATA section or a child element: of
/// `abc<!-- c -->def` it keeps `abc`, of `x<b>y</b>z` it keeps `x`. A CDATA section before
/// any text gives nothing: of `<![CDATA[q]]>tail` it keeps `tail`.
#[derive(Clone, Copy, PartialEq)]
enum TextState {
    NotStarted,
    Reading,
    Done,
}

impl Open {
    /// Something other than text inside the element: it ends the piece of text being read.
    fn interrupt(&mut self) {
        if self.text == TextState::Reading {
            self.text = TextState::Done;
        }
    }

    fn close(mut self) -> Result<Element, String> {
        if !self.raw_text.is_empty() {
            self.element.text = decode(&self.raw_text)
                .map_err(|reference| {
                    format!(
                        "the text of <{}> has {reference}, which makes the game crash",
                        self.element.name
                    )
                })?
                .into_owned();
        }
        Ok(self.element)
    }
}

/// Parse a whole update file into its root element, as the game reads it.
///
/// - Bytes that are not UTF-8 are read as Windows-1252, as an `.sql` is
///   ([`crate::apply::game_text`]).
/// - An end tag closes the element open last, whatever it names.
/// - At the end of the file, or at a tag or comment the end of the file cuts off, the elements
///   still open are closed: what is complete stays.
/// - What follows the first root element is not read. Text before it leaves nothing to apply.
/// - A tag with an attribute the game cannot read (`Name=X`, `Name` alone) is not there: what
///   is inside it belongs to the element around it, and its end tag closes that element.
///
/// An error is what the merge cannot read as the game does: a numeric character reference
/// that is cut short, or one in a base it does not take. The game drops the row or stops
/// reading the file there, and crashes on one in the text of an element.
pub(crate) fn parse(bytes: &[u8]) -> Result<Element, String> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let text = match std::str::from_utf8(bytes) {
        Ok(text) => Cow::Borrowed(text),
        Err(_) => Cow::Owned(crate::apply::game_text(bytes)),
    };

    let mut base = 0;
    let mut reader = lenient_reader(&text);
    let mut stack: Vec<Open> = Vec::with_capacity(8);

    loop {
        let before = base + usize::try_from(reader.buffer_position()).unwrap_or(usize::MAX);
        let event = match reader.read_event() {
            Ok(event) => event,
            // `<!` that starts no comment, CDATA or DOCTYPE, as in `<!foo>`: the game passes
            // over it. quick-xml reads no further, so a new reader goes on after its `>`.
            Err(quick_xml::Error::Syntax(SyntaxError::InvalidBangMarkup)) => {
                match text.get(before..).and_then(|rest| rest.find('>')) {
                    Some(end) => {
                        base = before + end + 1;
                        reader = lenient_reader(&text[base..]);
                        continue;
                    }
                    None => Event::Eof,
                }
            }
            // Each of the others is the end of the file cutting something off.
            Err(quick_xml::Error::Syntax(_)) => Event::Eof,
            Err(error) => {
                return Err(format!("XML error near byte {before}: {error}"));
            }
        };
        match event {
            Event::Start(start) => {
                if let Some(parent) = stack.last_mut() {
                    parent.interrupt();
                }
                if let Some(opened) = open(&start)? {
                    stack.push(opened);
                }
            }
            Event::Empty(start) => {
                if let Some(parent) = stack.last_mut() {
                    parent.interrupt();
                }
                let Some(opened) = open(&start)? else { continue };
                let element = opened.close()?;
                match stack.last_mut() {
                    Some(parent) => parent.element.children.push(element),
                    None => return Ok(element),
                }
            }
            Event::End(_) => {
                // An end tag before any root closes nothing.
                let Some(closed) = stack.pop() else { continue };
                let element = closed.close()?;
                match stack.last_mut() {
                    Some(parent) => parent.element.children.push(element),
                    None => return Ok(element),
                }
            }
            Event::Text(data) => {
                let raw = data.as_ref();
                let blank = raw.iter().all(u8::is_ascii_whitespace);
                let depth = stack.len();
                let Some(open) = stack.last_mut() else {
                    if blank {
                        continue;
                    }
                    return Ok(Element::nothing());
                };
                // A container (`<GameData>`, a table, a `<Row>` of child elements) has no
                // value, and blank text starts none.
                if depth <= 2
                    || open.text == TextState::Done
                    || (blank && open.text != TextState::Reading)
                {
                    continue;
                }
                open.text = TextState::Reading;
                // `text` is a `str`, so each piece of it is too.
                open.raw_text.push_str(&String::from_utf8_lossy(raw));
            }
            Event::GeneralRef(reference) => {
                let depth = stack.len();
                let Some(open) = stack.last_mut() else {
                    return Ok(Element::nothing());
                };
                if depth <= 2 || open.text == TextState::Done {
                    continue;
                }
                open.text = TextState::Reading;
                open.raw_text.push('&');
                open.raw_text.push_str(&String::from_utf8_lossy(&reference));
                open.raw_text.push(';');
            }
            Event::CData(_) | Event::Comment(_) | Event::PI(_) => {
                if let Some(open) = stack.last_mut() {
                    open.interrupt();
                }
            }
            Event::Decl(_) | Event::DocType(_) => {}
            Event::Eof => break,
        }
    }

    // The file ends with elements still open: the game closes them.
    let mut root = None;
    while let Some(closed) = stack.pop() {
        let element = closed.close()?;
        match stack.last_mut() {
            Some(parent) => parent.element.children.push(element),
            None => root = Some(element),
        }
    }
    Ok(root.unwrap_or_else(Element::nothing))
}

/// A reader of `text` that takes what the game takes: an end tag naming another element, or
/// none, an `&` that starts nothing, and `--` inside a comment.
fn lenient_reader(text: &str) -> Reader<&[u8]> {
    let mut reader = Reader::from_str(text);
    let config = reader.config_mut();
    config.check_end_names = false;
    config.allow_unmatched_ends = true;
    config.allow_dangling_amp = true;
    config.check_comments = false;
    reader
}

/// An element as it opens, or `None` for a tag with an attribute the game cannot read, which
/// is not there for the game: measured, `<Row Name=X>` is skipped and the `<Value>` inside it
/// is read as an operation of the table around it.
fn open(start: &BytesStart<'_>) -> Result<Option<Open>, String> {
    let name = String::from_utf8_lossy(start.name().as_ref()).into_owned();
    let mut attributes = Vec::new();
    // A column named twice is an error of the row, which the merge says as the game does.
    let mut read = start.attributes();
    read.with_checks(false);
    for attribute in read {
        let Ok(attribute) = attribute else {
            return Ok(None);
        };
        let key = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
        let raw = String::from_utf8_lossy(&attribute.value);
        let value = decode(&raw)
            .map_err(|reference| {
                format!(
                    "the {key} of a <{name}> has {reference}, which the game cannot read: it drops \
                     the row or stops reading the file there"
                )
            })?
            .into_owned();
        attributes.push((key, value));
    }
    Ok(Some(Open {
        element: Element {
            name,
            attributes,
            children: Vec::new(),
            text: String::new(),
        },
        raw_text: String::new(),
        text: TextState::NotStarted,
    }))
}

/// A value as the reader of the game takes it, measured in its loader. `&lt;`, `&gt;`,
/// `&amp;`, `&quot;` and `&apos;`, and `&#N;` and `&#xH;`, stand for their characters. One for
/// character 0 - `&#0;`, `&#;`, `&#x;` - ends the value, as a 0 ends a string in C, and one
/// past the last character of Unicode stands for nothing. Any other `&` stays as it is
/// written: `&nbsp;`, `&;`, `&amp b`, `Tom & Jerry`.
///
/// The error is a numeric reference without its `;`, with `X` for `x`, or with a digit its
/// base lacks (`&#233b`, `&#X41;`, `&#xZZ;`), as written.
fn decode(raw: &str) -> Result<Cow<'_, str>, String> {
    const NAMED: [(&str, char); 5] = [
        ("lt;", '<'),
        ("gt;", '>'),
        ("amp;", '&'),
        ("quot;", '"'),
        ("apos;", '\''),
    ];
    if !raw.contains('&') {
        return Ok(Cow::Borrowed(raw));
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        if let Some(number) = after.strip_prefix('#') {
            let (digits_on, radix) = match number.strip_prefix('x') {
                Some(hex) => (hex, 16),
                None => (number, 10),
            };
            let end = digits_on
                .find(|c: char| !c.is_digit(radix))
                .unwrap_or(digits_on.len());
            if !digits_on[end..].starts_with(';') {
                let written: String = rest[at..].chars().take(12).collect();
                return Err(format!("the character reference \"{written}\""));
            }
            let digits = &digits_on[..end];
            let code = if digits.is_empty() {
                0
            } else {
                u32::from_str_radix(digits, radix).unwrap_or(u32::MAX)
            };
            if code == 0 {
                return Ok(Cow::Owned(out));
            }
            if let Some(character) = char::from_u32(code) {
                out.push(character);
            }
            rest = &digits_on[end + 1..];
            continue;
        }
        match NAMED.iter().find(|(name, _)| after.starts_with(name)) {
            Some((name, character)) => {
                out.push(*character);
                rest = &after[name.len()..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    Ok(Cow::Owned(out))
}
