//! Font faces an SVG embeds in `@font-face` rules, each cut to the characters of the text
//! elements drawing with it.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::iter::Peekable;
use std::str::Chars;
use std::sync::Arc;

use base64::Engine as _;
use read_fonts::collections::IntSet;
use read_fonts::tables::os2::SelectionFlags;
use read_fonts::types::NameId;
use read_fonts::{FontRef, TableProvider as _};
use skera::{DEFAULT_DROP_TABLES, DEFAULT_LAYOUT_FEATURES, Plan, SubsetFlags};

use crate::asset::property;
use crate::xml::{Element, Node};

/// A font face that text naming its family draws with.
///
/// The SVG embeds it as WOFF2 cut to the characters of the text elements drawing with it, or
/// whole when it cannot be cut.
#[derive(Clone, PartialEq, Eq)]
pub struct Font {
    family: String,
    weight: u16,
    italic: bool,
    data: Arc<[u8]>,
}

/// Bytes that hold no single OpenType font.
#[derive(Debug, thiserror::Error)]
#[error("not an OpenType font: {0}")]
pub struct FontError(#[from] read_fonts::ReadError);

impl Font {
    /// The face in `data`, a TrueType or OpenType file, for text naming `family`, at the weight and
    /// slant its `OS/2` table states.
    ///
    /// # Errors
    /// Returns an error when `data` is not a single OpenType font.
    pub fn new(family: impl Into<String>, data: impl Into<Arc<[u8]>>) -> Result<Self, FontError> {
        let data = data.into();
        let font = FontRef::new(&data)?;
        font.selected_maxp()?;
        let (weight, italic) = font.os2().map_or((NORMAL, false), |os2| {
            let selection = os2.fs_selection();
            (
                os2.us_weight_class().clamp(1, 1000),
                selection.contains(SelectionFlags::ITALIC)
                    || selection.contains(SelectionFlags::OBLIQUE),
            )
        });
        Ok(Self {
            family: family.into(),
            weight,
            italic,
            data,
        })
    }

    /// Family that text names to draw with this face.
    #[must_use]
    pub fn family(&self) -> &str {
        &self.family
    }

    /// CSS weight of the face.
    #[must_use]
    pub fn weight(&self) -> u16 {
        self.weight
    }

    /// Whether the face is italic or oblique.
    #[must_use]
    pub fn is_italic(&self) -> bool {
        self.italic
    }

    /// WOFF2 of the face holding the glyphs of `drawn`, the whole file when it cannot be cut.
    fn cut(&self, drawn: &BTreeSet<char>) -> Cow<'_, [u8]> {
        self.subset(drawn)
            .map_or(Cow::Borrowed(&*self.data), Cow::Owned)
    }

    fn subset(&self, drawn: &BTreeSet<char>) -> Option<Vec<u8>> {
        let font = FontRef::new(&self.data).ok()?;
        let unicodes: IntSet<u32> = drawn.iter().copied().map(u32::from).collect();
        let mut names = IntSet::empty();
        names.insert_range(NameId::new(0)..=NameId::new(6));
        let mut languages = IntSet::empty();
        languages.insert(ENGLISH_UNITED_STATES);
        let plan = Plan::new(
            &IntSet::empty(),
            &unicodes,
            &font,
            SubsetFlags::default(),
            &DEFAULT_DROP_TABLES.iter().copied().collect(),
            &IntSet::all(),
            &DEFAULT_LAYOUT_FEATURES.iter().copied().collect(),
            &names,
            &languages,
        );
        let subset = skera::subset_font(&font, &plan).ok()?;
        ttf2woff2::encode(&subset, ttf2woff2::BrotliQuality::default()).ok()
    }
}

impl fmt::Debug for Font {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Font")
            .field("family", &self.family)
            .field("weight", &self.weight)
            .field("italic", &self.italic)
            .field("bytes", &self.data.len())
            .finish()
    }
}

const ENGLISH_UNITED_STATES: u16 = 0x0409;

const NORMAL: u16 = 400;

/// `@font-face` rules of the faces in `fonts` that the text in `trees` draws with, each cut to the
/// characters of the text elements it draws in, empty when none is drawn with.
///
/// A face holds every character of a text element it draws any of, since usvg shapes a whole text
/// element with the face of each span and draws it all in a fallback font when the face misses one.
pub(crate) fn faces(fonts: &[Font], trees: [&Element; 2]) -> String {
    let mut css = String::new();
    if fonts.is_empty() {
        return css;
    }
    let mut collector = Collector {
        fonts,
        ids: BTreeMap::new(),
        drawn: vec![BTreeSet::new(); fonts.len()],
        entered: Vec::new(),
        element: TextElement::default(),
    };
    for tree in trees {
        collector.index(tree);
    }
    for tree in trees {
        collector.walk(tree, Inherited::ROOT);
    }
    let engine = base64::engine::general_purpose::STANDARD;
    for (font, drawn) in fonts.iter().zip(&collector.drawn) {
        if drawn.is_empty() {
            continue;
        }
        let data = font.cut(drawn);
        css.push_str("@font-face{font-family:");
        quoted(&font.family, &mut css);
        if font.weight != NORMAL {
            let _ = write!(css, ";font-weight:{}", font.weight);
        }
        if font.italic {
            css.push_str(";font-style:italic");
        }
        let _ = write!(css, ";src:url(data:{};base64,", mime(&data));
        engine.encode_string(&*data, &mut css);
        css.push_str(")}");
    }
    css
}

/// Media type of a font file, read from its signature.
fn mime(data: &[u8]) -> &'static str {
    match data.get(..4) {
        Some(b"wOF2") => "font/woff2",
        Some(b"OTTO") => "font/otf",
        _ => "font/ttf",
    }
}

/// Appends `name` as a CSS string.
fn quoted(name: &str, css: &mut String) {
    css.push('"');
    for character in name.chars() {
        match character {
            '"' | '\\' => {
                css.push('\\');
                css.push(character);
            }
            control if control.is_control() => {
                let _ = write!(css, "\\{:x} ", u32::from(control));
            }
            other => css.push(other),
        }
    }
    css.push('"');
}

/// Family names of a `font-family` value, in order of preference, whitespace collapsed.
pub(crate) fn families(value: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut name = String::new();
    let mut quote = None;
    let mut characters = value.chars().peekable();
    while let Some(character) = characters.next() {
        match quote {
            _ if character == '\\' => name.extend(escaped(&mut characters)),
            Some(open) if character == open => quote = None,
            None if matches!(character, '"' | '\'') => quote = Some(character),
            None if character == ',' => names.push(collapsed(&std::mem::take(&mut name))),
            _ => name.push(character),
        }
    }
    names.push(collapsed(&name));
    names.retain(|name| !name.is_empty());
    names
}

/// The character of a CSS escape, read after its backslash.
fn escaped(characters: &mut Peekable<Chars<'_>>) -> Option<char> {
    let mut code = 0;
    let mut digits = 0;
    while digits < 6
        && let Some(digit) = characters.peek().and_then(|digit| digit.to_digit(16))
    {
        code = code * 16 + digit;
        digits += 1;
        characters.next();
    }
    if digits == 0 {
        return characters.next();
    }
    characters.next_if(char::is_ascii_whitespace);
    Some(
        char::from_u32(code)
            .filter(|character| *character != '\0')
            .unwrap_or(char::REPLACEMENT_CHARACTER),
    )
}

fn collapsed(name: &str) -> String {
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The weight a `font-weight` value gives text inheriting `inherited`.
pub(crate) fn weight(value: &str, inherited: u16) -> u16 {
    match value.trim() {
        "normal" => NORMAL,
        "bold" => 700,
        "bolder" => match inherited {
            ..350 => 400,
            350..550 => 700,
            550..900 => 900,
            _ => inherited,
        },
        "lighter" => match inherited {
            ..100 => inherited,
            100..550 => 100,
            550..750 => 400,
            _ => 700,
        },
        number => number
            .parse()
            .ok()
            .filter(|weight| (1..=1000).contains(weight))
            .unwrap_or(inherited),
    }
}

/// Whether a `font-style` value slants text that inherits `inherited`.
pub(crate) fn italic(value: &str, inherited: bool) -> bool {
    match value.trim() {
        "normal" => false,
        "italic" => true,
        slanted if slanted.starts_with("oblique") => true,
        _ => inherited,
    }
}

/// How far a face of `weight` is from `desired` in the CSS font matching order, nearest first.
fn weight_distance(desired: u16, weight: u16) -> (u8, u16) {
    if (NORMAL..=500).contains(&desired) {
        if (desired..=500).contains(&weight) {
            (0, weight - desired)
        } else if weight < desired {
            (1, desired - weight)
        } else {
            (2, weight - desired)
        }
    } else if desired < NORMAL {
        if weight <= desired {
            (0, desired - weight)
        } else {
            (1, weight - desired)
        }
    } else if weight >= desired {
        (0, weight - desired)
    } else {
        (1, desired - weight)
    }
}

/// Font properties text inherits.
#[derive(Clone, Copy)]
struct Inherited<'tree> {
    family: Option<&'tree str>,
    weight: u16,
    italic: bool,
    small_caps: bool,
    in_text: bool,
}

impl<'tree> Inherited<'tree> {
    const ROOT: Self = Self {
        family: None,
        weight: NORMAL,
        italic: false,
        small_caps: false,
        in_text: false,
    };

    /// The properties inside `element`.
    fn under(self, element: &'tree Element) -> Self {
        Self {
            family: property(element, "font-family").or(self.family),
            weight: property(element, "font-weight")
                .map_or(self.weight, |value| weight(value, self.weight)),
            italic: property(element, "font-style")
                .map_or(self.italic, |value| italic(value, self.italic)),
            small_caps: property(element, "font-variant").map_or(self.small_caps, |value| {
                value
                    .split_whitespace()
                    .any(|word| matches!(word, "small-caps" | "all-small-caps"))
            }),
            in_text: self.in_text || element.name == "text",
        }
    }
}

/// Characters each face holds.
struct Collector<'tree, 'fonts> {
    fonts: &'fonts [Font],
    ids: BTreeMap<&'tree str, &'tree Element>,
    drawn: Vec<BTreeSet<char>>,
    /// Targets of the `<use>` elements being walked, which a reference cycle would enter again.
    entered: Vec<&'tree str>,
    /// The text element being walked.
    element: TextElement,
}

/// Characters of a text element and the faces drawing any of them.
#[derive(Default)]
struct TextElement {
    characters: BTreeSet<char>,
    faces: BTreeSet<usize>,
}

impl<'tree> Collector<'tree, '_> {
    fn index(&mut self, element: &'tree Element) {
        if let Some(id) = element.id() {
            self.ids.entry(id).or_insert(element);
        }
        for child in element.elements() {
            self.index(child);
        }
    }

    fn walk(&mut self, element: &'tree Element, inherited: Inherited<'tree>) {
        if matches!(
            element.name.as_str(),
            "title" | "desc" | "metadata" | "style"
        ) {
            return;
        }
        let inside = inherited.under(element);
        if inside.in_text {
            self.element.faces.extend(self.face(&inside));
        }
        for child in &element.children {
            match child {
                Node::Element(child) => self.walk(child, inside),
                Node::Text(text) if inside.in_text => {
                    draw(text, inside.small_caps, &mut self.element.characters);
                }
                Node::Text(_) => {}
            }
        }
        if inside.in_text && !inherited.in_text {
            let TextElement { characters, faces } = std::mem::take(&mut self.element);
            for face in faces {
                self.drawn[face].extend(&characters);
            }
        }
        if element.name != "use" {
            return;
        }
        let Some((id, target)) = element
            .get("href")
            .or_else(|| element.get("xlink:href"))
            .and_then(|reference| reference.strip_prefix('#'))
            .and_then(|id| self.ids.get_key_value(id))
            .map(|(id, target)| (*id, *target))
        else {
            return;
        };
        if self.entered.contains(&id) {
            return;
        }
        self.entered.push(id);
        self.walk(target, inside);
        self.entered.pop();
    }

    /// Index of the face text with `inherited` properties draws with, by CSS font matching among
    /// the faces of the first family it names that has any.
    fn face(&self, inherited: &Inherited<'_>) -> Option<usize> {
        families(inherited.family?).iter().find_map(|name| {
            self.fonts
                .iter()
                .enumerate()
                .filter(|(_, font)| font.family.eq_ignore_ascii_case(name))
                .min_by_key(|(_, font)| {
                    (
                        font.italic != inherited.italic,
                        weight_distance(inherited.weight, font.weight),
                    )
                })
                .map(|(index, _)| index)
        })
    }
}

/// Adds the characters `text` draws to `drawn`, with the capitals small caps draw lowercase
/// letters with when the face has none of its own.
fn draw(text: &str, small_caps: bool, drawn: &mut BTreeSet<char>) {
    for character in text.chars() {
        let character = if matches!(character, '\t' | '\n' | '\r') {
            ' '
        } else {
            character
        };
        if character.is_control() {
            continue;
        }
        drawn.insert(character);
        if small_caps {
            drawn.extend(character.to_uppercase());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn family_names_read_back_from_the_css_strings_they_are_written_as() {
        for name in ["Say \"Hi\"", "back\\slash", "tab\u{7f}del", "plain"] {
            let mut css = String::new();
            quoted(name, &mut css);
            assert_eq!(families(&css), [name], "{css}");
        }
        assert_eq!(families(r"\41 B, 'C\'D'"), ["AB", "C'D"]);
    }
}
