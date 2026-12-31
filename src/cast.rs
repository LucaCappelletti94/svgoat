//! What the instances of a scene are drawn by, and the cast that fills their placeholders.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::de::{Error as _, MapAccess, Visitor};
use serde::ser::SerializeMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::geom::ViewBox;

/// What an instance is drawn by, in a scene file exactly one of the keys `placeholder`, `redraw`
/// and `drawing`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Drawn {
    /// The drawing that fills the placeholder.
    Placeholder(Placeholder),
    /// A drawing of the scene's own, in place of the placeholders it stands for.
    Redraw(Redraw),
    /// A drawing of the scene that stands for nothing recorded, by registry name.
    Scene(String),
}

const KEYS: &[&str] = &["placeholder", "redraw", "drawing"];

impl Serialize for Drawn {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(1))?;
        match self {
            Self::Placeholder(placeholder) => map.serialize_entry("placeholder", placeholder)?,
            Self::Redraw(redraw) => map.serialize_entry("redraw", redraw)?,
            Self::Scene(drawing) => map.serialize_entry("drawing", drawing)?,
        }
        map.end()
    }
}

/// Refuses every key but its own, so an instance flattening it refuses the keys it does not know.
impl<'de> Deserialize<'de> for Drawn {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(DrawnVisitor)
    }
}

struct DrawnVisitor;

impl<'de> Visitor<'de> for DrawnVisitor {
    type Value = Drawn;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("exactly one of `placeholder`, `redraw` and `drawing`")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Drawn, A::Error> {
        let mut drawn = None;
        while let Some(key) = map.next_key::<String>()? {
            let read = match key.as_str() {
                "placeholder" => Drawn::Placeholder(map.next_value()?),
                "redraw" => Drawn::Redraw(map.next_value()?),
                "drawing" => Drawn::Scene(map.next_value()?),
                unknown => return Err(A::Error::unknown_field(unknown, KEYS)),
            };
            if drawn.replace(read).is_some() {
                return Err(A::Error::custom(
                    "an instance has only one of `placeholder`, `redraw` and `drawing`",
                ));
            }
        }
        drawn.ok_or_else(|| {
            A::Error::custom("an instance needs one of `placeholder`, `redraw` and `drawing`")
        })
    }
}

impl Drawn {
    /// The placeholder it leaves open, absent for a drawing of the scene.
    pub(crate) fn placeholder(&self) -> Option<Placeholder> {
        match self {
            Self::Placeholder(placeholder) => Some(placeholder.clone()),
            Self::Redraw(_) | Self::Scene(_) => None,
        }
    }

    /// What part `part` of this is drawn by once it comes loose, `drawing` naming that part of
    /// the drawing shown.
    pub(crate) fn piece(&self, part: &str, drawing: &str) -> Self {
        match self {
            Self::Placeholder(placeholder) => Self::Placeholder(placeholder.clone().part(part)),
            Self::Redraw(redraw) => Self::Redraw(Redraw {
                drawing: drawing.to_owned(),
                ..redraw.clone()
            }),
            Self::Scene(_) => Self::Scene(drawing.to_owned()),
        }
    }
}

/// A drawing a scene leaves open, in a scene file its key alone or a table of its fields.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "PlaceholderData", into = "PlaceholderData")]
pub struct Placeholder {
    /// Key the cast fills. Instances naming one key share its fill.
    pub key: String,
    /// View of the fill to show, its main drawing when absent.
    pub view: Option<String>,
    /// Part of that drawing to show alone, all of it when absent.
    pub part: Option<String>,
}

/// [`Placeholder`] as a scene file writes it.
#[derive(Serialize, Deserialize)]
#[serde(
    untagged,
    expecting = "a placeholder is a key or a table of `key`, `view` and `part`"
)]
enum PlaceholderData {
    Key(String),
    Table(PlaceholderTable),
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PlaceholderTable {
    key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    view: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    part: Option<String>,
}

impl From<PlaceholderData> for Placeholder {
    fn from(data: PlaceholderData) -> Self {
        match data {
            PlaceholderData::Key(key) => Self::new(key),
            PlaceholderData::Table(PlaceholderTable { key, view, part }) => {
                Self { key, view, part }
            }
        }
    }
}

impl From<Placeholder> for PlaceholderData {
    fn from(placeholder: Placeholder) -> Self {
        match placeholder {
            Placeholder {
                key,
                view: None,
                part: None,
            } => Self::Key(key),
            Placeholder { key, view, part } => Self::Table(PlaceholderTable { key, view, part }),
        }
    }
}

impl Placeholder {
    /// The main drawing of what fills `key`.
    #[must_use]
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            view: None,
            part: None,
        }
    }

    /// Shows view `view` of the fill.
    #[must_use]
    pub fn view(mut self, view: impl Into<String>) -> Self {
        self.view = Some(view.into());
        self
    }

    /// Shows part `part` alone.
    #[must_use]
    pub fn part(mut self, part: impl Into<String>) -> Self {
        self.part = Some(part.into());
        self
    }
}

impl From<&str> for Placeholder {
    fn from(key: &str) -> Self {
        Self::new(key)
    }
}

impl From<String> for Placeholder {
    fn from(key: String) -> Self {
        Self::new(key)
    }
}

impl fmt::Display for Placeholder {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(part) = &self.part {
            write!(formatter, "part `{part}` of ")?;
        }
        if let Some(view) = &self.view {
            write!(formatter, "view `{view}` of ")?;
        }
        write!(formatter, "placeholder `{}`", self.key)
    }
}

/// Room the drawing filling a placeholder takes at most, in the units the instance is placed in.
/// The whole drawing is shown as if drawn at the largest size within it, its proportions kept and
/// its strokes and their dashes resized with it, and a part shown alone at the size it has in the
/// drawing it is taken from. What an instance holds or carries, and the steps that move that or its
/// parts, are in the units of the room, whatever size the fill is drawn at.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fit {
    /// Greatest width.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Greatest height.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Drawing of the fill whose size is measured, the one shown when absent, so views drawn at
    /// one scale come out at one scale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub measured: Option<Measured>,
}

/// A drawing of a fill, in a scene file `"main"` or a table of `view`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Measured {
    /// Its main drawing.
    Main,
    /// Its view of this name.
    View(String),
}

impl Fit {
    /// At most `width` wide.
    #[must_use]
    pub fn width(width: f64) -> Self {
        Self {
            width: Some(width),
            ..Self::default()
        }
    }

    /// At most `height` high.
    #[must_use]
    pub fn height(height: f64) -> Self {
        Self {
            height: Some(height),
            ..Self::default()
        }
    }

    /// At most `width` wide and `height` high.
    #[must_use]
    pub fn within(width: f64, height: f64) -> Self {
        Self {
            width: Some(width),
            height: Some(height),
            measured: None,
        }
    }

    /// Measures `measured` in place of the drawing shown.
    #[must_use]
    pub fn measured(mut self, measured: Measured) -> Self {
        self.measured = Some(measured);
        self
    }

    /// Factor that brings a drawing of `view_box` to the room, which is also how much further
    /// apart than drawn its anchors come to lie.
    ///
    /// # Errors
    /// [`FitError::Empty`] when it states neither side and [`FitError::NotPositive`] for a side
    /// that is not positive and finite.
    pub fn ratio(&self, view_box: ViewBox) -> Result<f64, FitError> {
        let sides = [(self.width, view_box.width), (self.height, view_box.height)];
        let mut ratio: Option<f64> = None;
        for (room, side) in sides {
            let Some(room) = room else { continue };
            if !(room.is_finite() && room > 0.0) {
                return Err(FitError::NotPositive(room));
            }
            let own = room / side;
            ratio = Some(ratio.map_or(own, |other| libm::fminimum_num(other, own)));
        }
        ratio.ok_or(FitError::Empty)
    }
}

/// Why a `fit` gives no size.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum FitError {
    /// It states neither a width nor a height.
    #[error("states neither a width nor a height")]
    Empty,
    /// A side is not a positive finite number.
    #[error("states a side of {0}, which is not positive and finite")]
    NotPositive(f64),
    /// The instance shows a drawing of the scene or a redraw, whose size is known.
    #[error("is given to a drawing that fills no placeholder")]
    NotOpen,
}

/// A drawing of the scene's own that stands for placeholders without showing their fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Redraw {
    /// Keys of the placeholders it stands for, at least one.
    pub of: Vec<String>,
    /// Registry name of the drawing shown.
    pub drawing: String,
    /// Fills it is a true picture of.
    pub fits: Fits,
    /// Why the scene does not show the fills themselves.
    pub reason: String,
}

/// The drawings a redraw is a true picture of, in a scene file `"any"` or a list of names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "FitsData", into = "FitsData")]
pub enum Fits {
    /// Whatever fills the placeholders.
    Any,
    /// These registry names alone, compared with the main drawing of each fill.
    Drawings(BTreeSet<String>),
}

/// [`Fits`] as a scene file writes it.
#[derive(Serialize, Deserialize)]
#[serde(untagged, expecting = "`fits` is \"any\" or a list of drawings")]
enum FitsData {
    Word(Word),
    Drawings(BTreeSet<String>),
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Word {
    Any,
}

impl From<FitsData> for Fits {
    fn from(data: FitsData) -> Self {
        match data {
            FitsData::Word(Word::Any) => Self::Any,
            FitsData::Drawings(drawings) => Self::Drawings(drawings),
        }
    }
}

impl From<Fits> for FitsData {
    fn from(fits: Fits) -> Self {
        match fits {
            Fits::Any => Self::Word(Word::Any),
            Fits::Drawings(drawings) => Self::Drawings(drawings),
        }
    }
}

impl Fits {
    /// Whether a redraw is a true picture of `drawing`.
    #[must_use]
    pub fn allows(&self, drawing: &str) -> bool {
        match self {
            Self::Any => true,
            Self::Drawings(drawings) => drawings.contains(drawing),
        }
    }
}

/// What fills the placeholders of a scene, by key.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Cast(BTreeMap<String, Fill>);

impl Cast {
    /// A cast filling nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self(BTreeMap::new())
    }

    /// Fills `key` with `fill`, in place of what filled it.
    #[must_use]
    pub fn fill(mut self, key: impl Into<String>, fill: impl Into<Fill>) -> Self {
        self.0.insert(key.into(), fill.into());
        self
    }

    /// Whether it fills nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// What fills `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Fill> {
        self.0.get(key)
    }
}

/// The drawings of one thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fill {
    /// Registry name of its main drawing, `ASSET/PART` included.
    pub drawing: String,
    /// Registry names of its other views, such as `above` or `section`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub views: BTreeMap<String, String>,
}

impl Fill {
    /// A fill of one drawing.
    #[must_use]
    pub fn new(drawing: impl Into<String>) -> Self {
        Self {
            drawing: drawing.into(),
            views: BTreeMap::new(),
        }
    }

    /// Adds `drawing` as its view `view`.
    #[must_use]
    pub fn view(mut self, view: impl Into<String>, drawing: impl Into<String>) -> Self {
        self.views.insert(view.into(), drawing.into());
        self
    }

    /// Registry name of its view `view`, of its main drawing when absent.
    #[must_use]
    pub fn seen(&self, view: Option<&str>) -> Option<&str> {
        match view {
            None => Some(&self.drawing),
            Some(view) => self.views.get(view).map(String::as_str),
        }
    }
}

impl From<&str> for Fill {
    fn from(drawing: &str) -> Self {
        Self::new(drawing)
    }
}

/// What a scene needs of the drawings it leaves open.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Needs {
    /// What it uses of each placeholder, one it uses nothing of included. A part shown alone also
    /// counts among the parts of the drawing it is taken from. One whose paint or material alone it
    /// reads is here too, though it draws no instance of it.
    pub placeholders: BTreeMap<Placeholder, DrawingNeeds>,
    /// Ids the scene names that it does not list, as those of instances it takes over from the
    /// scene it continues, whose needs are absent from `placeholders`.
    pub unresolved: BTreeSet<String>,
}

/// What a scene uses of one drawing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DrawingNeeds {
    /// Parts.
    pub parts: BTreeSet<String>,
    /// Anchors.
    pub anchors: BTreeSet<String>,
    /// States.
    pub states: BTreeSet<String>,
    /// Colour slots it binds. A drawing without one of them still fills the placeholder.
    pub slots: BTreeSet<String>,
    /// Whether a composite plays the act the drawing names.
    pub act: bool,
    /// Whether something lies inside it.
    pub inside: bool,
    /// Paints it reads, which the main drawing may state for a view that states none.
    pub paints: BTreeSet<String>,
    /// Whether it reads the material, which the main drawing may state for a view that states none.
    pub material: bool,
}

/// Something a scene needs that a fill lacks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmet {
    /// Placeholder the scene needs it of.
    pub placeholder: Placeholder,
    /// Registry name of the drawing that lacks it.
    pub drawing: String,
    /// What it lacks.
    pub lack: Lack,
}

impl fmt::Display for Unmet {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (placeholder, drawing) = (&self.placeholder, &self.drawing);
        write!(
            formatter,
            "{placeholder}, filled by `{drawing}`, {}",
            self.lack
        )
    }
}

/// What a fill can lack.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Lack {
    /// The view of this name.
    #[error("has no view `{0}`")]
    View(String),
    /// Any drawing, the registry holding none of its name.
    #[error("names no registered asset")]
    Asset,
    /// The part of this name.
    #[error("has no part `{0}`")]
    Part(String),
    /// The anchor of this name.
    #[error("has no anchor `{0}`")]
    Anchor(String),
    /// The state of this name.
    #[error("has no state `{0}`")]
    State(String),
    /// An act.
    #[error("names no act")]
    Act,
    /// An inside.
    #[error("has no inside")]
    Inside,
    /// The paint of this name.
    #[error("states no paint `{0}`")]
    Paint(String),
    /// A material.
    #[error("states no material")]
    Material,
}

/// A redraw that does not state what it must.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RedrawError {
    /// It names no placeholder.
    #[error("stands for no placeholder")]
    NoKeys,
    /// It gives no reason.
    #[error("gives no reason")]
    NoReason,
}

/// An instance of a built scene with the drawing it was resolved to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawnInstance {
    /// Instance id.
    pub id: String,
    /// What it is drawn by.
    pub drawn: Drawn,
    /// Registry name of the drawing shown.
    pub drawing: String,
}
