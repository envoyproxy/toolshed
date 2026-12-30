//! What a plugin asks the core to show.
//!
//! A plugin does not draw. It returns a `View`: plain data that names components the core
//! has. The core renders it (`app::render`), so every plugin looks like the rest of the site.
//! A `View` crosses from the plugin to the core as JSON.
//!
//! Nothing here touches the browser, so a plugin's views are tested natively.
//!
//! A view is not only read. A link, a row of a table that can be picked, a control of a row
//! of filters (`Node::Filters`) and the paging line of a list (`Node::More`) can each carry
//! an `Action`: a message the core sends to the plugin when the reader uses it. A control and
//! a paging line add what was chosen to the message's arguments, as `value`. The plugin
//! answers by changing what it keeps (`app::store`), and the core then asks it for its view
//! again. A button to save a file (`Node::Download`) carries an `Action` too, and the plugin
//! answers it with the file (`file`).
//!
//! A dialog (`Node::Dialog`) keeps no state of its own. The plugin says whether it is open
//! from the page's query, and its button and its close each go to a page.
//!
//! Links are only made to `https://`, to somewhere on the site (`safe_href`), or to the site's
//! own data, wherever its configuration says that is. Numbers
//! must be finite: JSON has no NaN or infinity, and writes them as `null`. A number that must
//! be there is read from `null` as 0, and a sort key (`Key`) as none. A field that is missing from the JSON is its
//! default, so a plugin built before a field was added is still read.

use serde::{Deserialize, Deserializer, Serialize};

/// Reads a number that may be `null`, as JSON writes a number that is not finite, as 0.
fn number<'de, D: Deserializer<'de>>(of: D) -> Result<f64, D::Error> {
    Ok(Option::<f64>::deserialize(of)?.unwrap_or_default())
}

/// A point of a chart, such as a week: its value, if there is one, what is said of it on
/// hover, and where it links to, if anywhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    pub value: Option<f64>,
    pub tip: String,
    pub href: Option<String>,
}

/// A rate to compare a line chart with. It is drawn as a faint line across the chart, with
/// its name at the right end. `class` sets its dashes and colour.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Mark {
    pub name: String,
    #[serde(deserialize_with = "number")]
    pub value: f64,
    pub class: String,
}

/// What is shown, in order.
pub type View = Vec<Node>;

/// Whether a link under the site's data is one the core will make. `data` is where the data
/// is. Only a data root that is an absolute URL needs this: a link under any other already
/// stays on the site, and `safe_href` decides it.
pub fn data_href(href: &str, data: &str) -> bool {
    let absolute = ["https://", "http://"].iter().any(|scheme| data.strip_prefix(scheme).is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/')));
    let clean = |rest: &str| !rest.contains(|c: char| c == '\\' || c.is_whitespace() || c.is_control());
    absolute && data.ends_with('/') && href.strip_prefix(data).is_some_and(clean)
}

/// Whether the core will make a link to this. It must be `https://` and a host, or stay on
/// the site: `#/…`, a path or a query, with no scheme and no host. Anything else, such as
/// `javascript:` or `//elsewhere`, is not linked when the view is rendered.
pub fn safe_href(href: &str) -> bool {
    if href.contains(|c: char| c == '\\' || c.is_whitespace() || c.is_control()) {
        return false;
    }
    if let Some(rest) = href.strip_prefix("https://") {
        return !rest.starts_with(['/', '?', '#', ':', '@']) && !rest.is_empty();
    }
    let scheme = href.split(['/', '?', '#']).next().unwrap_or_default();
    !scheme.contains(':') && !href.starts_with("//")
}

/// How a heading, note or fold is coloured. A heading and a fold are coloured for `Failed`,
/// and a note for `Problem` and `Nothing`. Any other tone is drawn plain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    #[default]
    Plain,
    /// Something failed.
    Failed,
    /// Something could not be fetched or read.
    Problem,
    /// There is nothing to show, which is said in the middle of the page.
    Nothing,
    /// What follows is set aside: kept in view, but not part of the main list.
    Aside,
}

/// How something is going, which is coloured and also said in words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Good,
    Warn,
    Bad,
    /// Nothing to act on yet. It is drawn as secondary text.
    #[default]
    Quiet,
}

impl State {
    /// What the state is said as, where nothing more is said of it, as to a screen reader.
    pub fn words(self) -> &'static str {
        match self {
            State::Good => "Good",
            State::Warn => "Needs a look",
            State::Bad => "Bad",
            State::Quiet => "Quiet",
        }
    }
}

/// A message to a plugin. The core sends it when the reader does what carries it: follows a
/// link, picks a row, uses a control or a paging line, or presses a download. `name` starts with a plugin's name and a `/`, and the core sends it to
/// that plugin, as a request of that name. A plugin's view keeps only the actions named for
/// that plugin (`own`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Action {
    pub name: String,
    pub args: serde_json::Value,
}

/// What a link is to on the forge, which the core marks it with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Marked {
    Pull,
    Issue,
    /// Anything else on the forge, marked with the forge's own mark.
    Forge,
}

/// How large a share of something passed. It is drawn as a colour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rate {
    /// There is no rate, as when CI did not run.
    #[default]
    None,
    /// Under 80%.
    Low,
    /// 80% or more.
    Fair,
    /// 90% or more.
    Good,
    /// All of it.
    Full,
    /// Not a rate of one thing: the tab for all of them, which is drawn outlined. A row of
    /// tabs with this tab is drawn filled even when no other tab has a rate.
    All,
}

impl Rate {
    /// The colour for a rate out of 100.
    pub fn of(rate: Option<f64>) -> Rate {
        match rate {
            None => Rate::None,
            Some(rate) if rate >= 100.0 => Rate::Full,
            Some(rate) if rate >= 90.0 => Rate::Good,
            Some(rate) if rate >= 80.0 => Rate::Fair,
            Some(_) => Rate::Low,
        }
    }
}

/// A cell of a grid: a rate as a colour, which may link somewhere.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridCell {
    pub text: String,
    /// What is said on hover.
    pub title: String,
    /// Where it goes. The link is only made if it is safe (`safe_href`).
    pub href: Option<String>,
    pub rate: Rate,
    /// What a cell with no text shows by its colour, for its flash: it flashes when this
    /// changes. Without it, it flashes when its title changes.
    pub shows: Option<String>,
}

/// A row of a grid: what it is of, its cells, and its total.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GridRow {
    pub name: String,
    /// Where the name goes. The link is only made if it is safe (`safe_href`).
    pub href: Option<String>,
    pub cells: Vec<GridCell>,
    pub total: GridCell,
}

/// A grid of rates: a row for each of something, such as a branch, and a column for each
/// period, such as a month or a day, with a total at the end of each row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grid {
    /// The heading of each column, and where it goes if it is a link.
    pub head: Vec<(String, Option<String>)>,
    /// The heading of the totals.
    pub total: String,
    pub rows: Vec<GridRow>,
    /// The column picked out, such as the day in view.
    pub current: Option<usize>,
    /// Whether the cells are small and show their rate only by their colour.
    pub dots: bool,
    /// With a key, a row flashes when it is new, and a cell when what it says changes.
    pub flash: Option<String>,
}

/// How a run went, which a dot is coloured by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Went {
    Passed,
    Failed,
    Cancelled,
    Pending,
    #[default]
    Other,
    /// It did not run. The dot is drawn as an outline.
    None,
}

/// One control in a row of filters. Using it sends its action. The core adds what was chosen
/// to the action's arguments, as `value`, if the arguments are an object or null. A control
/// with no action is drawn disabled.
///
/// A control with a `param` keeps its value in the page's address instead: changing it goes to
/// the page with that query name set to the new value, or taken out when the value is empty,
/// and every paged table on the page back to its first page. The plugin reads the value back
/// from the page's query, as it reads a filter link's. A `param` must not be empty, and has no
/// `.`, which names what a table keeps, and no control characters (`sift::named`). A control
/// with any other `param` is drawn disabled, whatever its action.
///
/// A control shows what the view says is chosen. A plugin that takes a control's message
/// writes the choice to what it keeps, which has the core ask for its views again, and gives
/// the choice back in the view. The control shows what the reader chose until a view says
/// something else for it, and then what that says. If none does, as when the plugin did not
/// take the choice, the control shows what the view says once two seconds have passed, no
/// fetch of the data plugins and pages read is on its way (a fetch counts for its first 30
/// seconds; one that takes longer still finishes and is used), and the reader is not on the
/// control.
///
/// A control in a row at the top level of a view stays the same one, with what the reader has
/// typed in it, as the views are drawn again. It is known by its kind, and its `param` or label,
/// or for a button its place in the row. One with an action that is about
/// one item says which in the action's arguments, so that what was chosen for one item is not
/// shown for another (the README says when it is).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Control {
    /// A list to choose one from. `options` are each a value and its label. Choosing one
    /// sends the action with the option's value as `value`.
    Choice {
        /// What the list chooses, for screen readers.
        #[serde(default)]
        label: String,
        #[serde(default)]
        options: Vec<(String, String)>,
        /// The value of the option that is chosen now.
        #[serde(default)]
        chosen: String,
        #[serde(default)]
        act: Option<Action>,
        /// The query name that keeps the choice, in place of `act`.
        #[serde(default)]
        param: Option<String>,
    },
    /// A text field. Changing it (on Enter, or when the focus leaves it) sends the action with
    /// the text as `value`, or with a `param` goes to the page with the text.
    Text {
        /// What the field is for, shown beside it.
        #[serde(default)]
        label: String,
        #[serde(default)]
        value: String,
        /// Shown in the field while it is empty.
        #[serde(default)]
        placeholder: String,
        #[serde(default)]
        act: Option<Action>,
        /// The query name that keeps the text, in place of `act`.
        #[serde(default)]
        param: Option<String>,
        /// Drawn at the start of the field, in place of the label, which is then only read
        /// out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
    },
    /// A checkbox. Ticking or clearing it sends the action with `value` true or false.
    ///
    /// With a `param`, the box shows what the page's query says (`checked_by`), and `checked`
    /// is not used: `1` is ticked, `0` is clear, and no value, or another, is `default`.
    /// Changing it writes `1` or `0`, or takes the name out when the box is then as `default`
    /// says (`check_value`), so a box that is ticked unless the reader clears it has
    /// `default: true`.
    Check {
        /// What the box is for, shown beside it.
        #[serde(default)]
        label: String,
        #[serde(default)]
        checked: bool,
        #[serde(default)]
        act: Option<Action>,
        /// The query name that keeps whether it is ticked, in place of `act`.
        #[serde(default)]
        param: Option<String>,
        /// Whether the box is ticked when the query does not say, with a `param`.
        #[serde(default)]
        default: bool,
    },
    /// A button. Pressing it sends the action as it is.
    Button {
        #[serde(default)]
        text: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        act: Option<Action>,
        /// Drawn as one thing that is chosen, which pressing clears.
        #[serde(default)]
        chosen: bool,
        /// Keeps its place in the row, and is not shown or pressed.
        #[serde(default)]
        hidden: bool,
    },
}

/// Whether a `Check` with a `param` is ticked, as the query's value for it says: `1` is ticked,
/// `0` is clear, and none, or another value, is its `default`.
pub fn checked_by(said: Option<&str>, default: bool) -> bool {
    match said {
        Some("1") => true,
        Some("0") => false,
        _ => default,
    }
}

/// What a `Check` with a `param` writes in the query when it is ticked or cleared: nothing,
/// which takes the name out, when that is its `default`, else `1` or `0`.
pub fn check_value(ticked: bool, default: bool) -> &'static str {
    match (ticked == default, ticked) {
        (true, _) => "",
        (false, true) => "1",
        (false, false) => "0",
    }
}

/// A small square for one of a row of things, such as a workflow's latest run on a commit.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dot {
    pub went: Went,
    /// Where it goes. It is only a link if this is safe (`safe_href`).
    pub href: Option<String>,
    /// What is said on hover.
    pub title: String,
}

/// How a count is shaded: as what passed, failed or was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Shade {
    Passed,
    Failed,
    Cancelled,
}

/// A small icon, drawn in the colour of the text around it. It is a list of SVG paths, and
/// the core builds the SVG, so an icon cannot carry script or other markup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Icon {
    /// The SVG `viewBox`.
    pub view_box: String,
    pub width: u32,
    pub height: u32,
    /// The `d` of each path.
    pub paths: Vec<String>,
}

/// How a link looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LinkLook {
    #[default]
    Plain,
    /// Its text is a name from code, such as a test target.
    Code,
    /// A small outlined pill, for a secondary link beside a main one. Only styled in the
    /// first line of a `Fold` item so far. Nothing is drawn for one that is not safe to link.
    Pill,
    /// Something to do, drawn as a button.
    Action,
    /// A short link beside a main one, such as to its changes. Its `title` is also what a
    /// screen reader calls it.
    Beside,
    /// An id before a name, such as `#1234` or `1.40`: quieter than the name, in a fixed-width
    /// font, and at least six characters wide and aligned to its end, so the names after ids
    /// of up to six characters and without an icon or mark line up down a column. An icon or
    /// mark is in the six characters. It keeps its look when it is locked or the core does
    /// not link to its `href`.
    Id,
    /// A link to something that matters less here, in the muted colour of secondary text. It
    /// keeps its look when it is locked or the core does not link to its `href`.
    Quiet,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    /// Where it goes. Without one it is drawn as a link that goes nowhere.
    pub href: Option<String>,
    pub text: String,
    /// What is said on hover.
    pub title: Option<String>,
    pub look: LinkLook,
    /// Drawn before the text.
    pub icon: Option<Icon>,
    /// What it is to on the forge. The core draws the forge's mark for that before the text.
    pub mark: Option<Marked>,
    /// Sent to the plugin when the reader follows the link, in this tab or a new one. The
    /// link still goes where it goes.
    pub act: Option<Action>,
    /// Why the link cannot be followed yet. With this it is drawn as disabled, goes nowhere,
    /// and says why on hover.
    pub locked: Option<String>,
    /// In a dialog, a word given to the plugin as `slot::Page::asked` until the dialog closes or the
    /// reader goes elsewhere. It is drawn as a button, which goes nowhere: the word is never in the
    /// address or in history, so a reload or a shared link does not have it.
    pub asks: Option<String>,
}

/// How a table is laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TableLook {
    #[default]
    Plain,
    /// Each row has a small chart, so cells are centred on it.
    Trends,
    /// A row per event, ruled, with the last column wide and free to wrap. Its column widths
    /// suit the table of a test's failures so far.
    Events,
    /// A row per span of days: two narrow date columns, then whose it is.
    Spans,
    /// A table that may be wider than the page. It then scrolls sideways on its own.
    Wide,
}

/// A column heading.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Head {
    pub text: String,
    /// Whether the column holds numbers, which are right-aligned.
    pub number: bool,
    /// Names the column for the site's stylesheet, which can then size it. The core puts the
    /// name on the heading and on each cell of the column, as a class. Lowercase letters,
    /// digits and `-` only.
    pub name: String,
    /// What is said on hover.
    pub title: Option<String>,
    /// An icon drawn in place of the text, which is kept for screen readers and shown on hover
    /// when there is no `title`. A core that does not support icons draws the text.
    pub icon: Option<Icon>,
    /// Where the heading links to, if anywhere. A core that does not support links draws the
    /// heading as plain text. A heading with a link keeps it in a table with `sift`, and the
    /// table is not sorted by its column, whatever `sort` says.
    pub href: Option<String>,
    /// The overall state of the column, used to colour the heading. `Quiet` is drawn plain.
    pub state: Option<State>,
    /// Whether the reader can sort the table by this column, in a table with `sift`. The
    /// column needs a `name`, which the query of the URL calls it by, with no `.` in it and not
    /// starting with `-`, and no `href`: a heading that links somewhere is not sorted by. It is
    /// first sorted the way the table's `order` is, if that is by it, and otherwise down if it
    /// holds numbers and up if not.
    pub sort: bool,
}

impl Head {
    pub fn text(text: &str) -> Head {
        Head { text: text.into(), ..Head::default() }
    }

    pub fn number(text: &str) -> Head {
        Head { text: text.into(), number: true, ..Head::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Cell {
    /// Anything.
    Of(View),
    /// What the row is of: a row heading.
    Name(String),
    /// A row heading that is more than text.
    Head(View),
    /// A number. With a shade it is coloured as deep as `value` is of `most`.
    Count {
        #[serde(default)]
        text: String,
        #[serde(default)]
        shade: Option<Shade>,
        #[serde(default, deserialize_with = "number")]
        value: f64,
        #[serde(default, deserialize_with = "number")]
        most: f64,
    },
    /// Secondary text.
    Muted(String),
    /// A rate, with the cell filled in its colour. `title`, if there is one, is said on hover
    /// and to a screen reader after the text.
    Rate {
        #[serde(default)]
        text: String,
        #[serde(default)]
        rate: Rate,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// A cell that says more on hover.
    Said {
        #[serde(default)]
        of: View,
        #[serde(default)]
        title: Option<String>,
        /// How far gone it is, from 0 to 3. The cell is shaded deeper for each step.
        #[serde(default)]
        step: Option<u8>,
        /// Whether it is the row's heading.
        #[serde(default)]
        head: bool,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Table {
    pub look: TableLook,
    pub head: Vec<Head>,
    pub rows: Vec<Vec<Cell>>,
    /// The row to pick out, such as the one for now.
    pub current: Option<usize>,
    /// With a key, the rows are shown a page at a time, with bars to go between the pages and
    /// choose how many rows a page has. The page is in the query of the URL, under the key
    /// (`sift::page_href`), and how many rows a page has is kept in the browser, by the key. A
    /// key starts with the plugin's name and a `/`, and has no `.` in it: a table whose key
    /// has one is drawn whole, as though it had none. Sorting, filtering or searching a table
    /// with `sift` goes back to its first page.
    pub paged: Option<String>,
    /// How many rows a page of a paged table has until the reader chooses: one of 10, 20, 50
    /// or 100. Without it, or with another number, 20.
    pub per_page: Option<usize>,
    /// Where a paged table has its bars (`Bars`).
    pub bars: Bars,
    /// Names the table for the site's stylesheet, as classes. Words of lowercase letters,
    /// digits and `-`, with spaces between.
    pub name: String,
    /// With a key, a row flashes when it is new or changed since the data was last updated.
    /// `keys` then has, for each row, what the row is known by and a fingerprint of what it
    /// shows. A key starts with the plugin's name and a `/`.
    pub flash: Option<String>,
    pub keys: Vec<(String, u64)>,
    /// What is said in place of the table when it has no rows. When a table with `sift` has
    /// rows and its filters leave none, the core says that nothing matches instead.
    pub empty: Option<String>,
    /// The rows that matter less, by their place. They are drawn as secondary text.
    pub faded: Vec<usize>,
    /// What picking each row does, by the row's place. A row with an action is drawn as one
    /// the reader can pick, and the action is sent when they click it.
    pub picks: Vec<Option<Action>>,
    /// What a row that can be picked says on hover.
    pub pick_title: Option<String>,
    /// The row that is picked now.
    pub picked: Option<usize>,
    /// With a key, the reader can sort the rows, filter them by `facets` and search them.
    /// What they chose is kept in the query of the URL, under the key, so tables with the same
    /// key share it. A key starts with the plugin's name and a `/`, and has no `.` in it: a
    /// table with a key that has one is drawn as though it had none. `current`, `picked`,
    /// `faded`, `picks` and `keys` still say rows by their place in `rows`, and a paged table
    /// pages what is left (`sift`).
    pub sift: Option<String>,
    /// What each row is sorted and filtered by, by its place.
    pub about: Vec<About>,
    /// What the rows can be filtered by, drawn above the table as rows of tabs with counts.
    pub facets: Vec<Facet>,
    /// With a placeholder, a box to search the rows by their `About::text`: a row is found if
    /// each word of what is typed is in its text, in any case.
    pub search: Option<String>,
    /// How the rows are sorted when the URL says nothing: a column's name, or `-` and its name
    /// for the other way. Without it they are in the order they are given.
    pub order: Option<String>,
}

/// Where a paged table has its bars. A bar is drawn only while there is more than one page,
/// or more rows than the smallest page has (`sift::PAGE_SIZES`), so a smaller page can be
/// chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Bars {
    /// Below the rows, and above them too in a table with `sift`, whether it can be sorted,
    /// filtered or searched.
    #[default]
    Auto,
    Bottom,
    Both,
}

/// What a sortable value is. Sorted up, numbers are before text, and text is compared without
/// its case, then as it is; sorted down, all of that is the other way. A row with none for a
/// column is last, whichever way it is sorted. A number that is not finite is none: `From`
/// makes it none, and it crosses as JSON as `null`, which is read as none.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "KeyRead")]
pub enum Key {
    #[default]
    None,
    Text(String),
    Number(f64),
}

/// A `Key` as it is read, with a number that may be `null`.
#[derive(Deserialize)]
enum KeyRead {
    None,
    Text(String),
    Number(Option<f64>),
}

impl From<KeyRead> for Key {
    fn from(read: KeyRead) -> Key {
        match read {
            KeyRead::None => Key::None,
            KeyRead::Text(text) => Key::Text(text),
            KeyRead::Number(number) => number.into(),
        }
    }
}

impl From<&str> for Key {
    fn from(text: &str) -> Key {
        Key::Text(text.into())
    }
}

impl From<String> for Key {
    fn from(text: String) -> Key {
        Key::Text(text)
    }
}

impl From<&String> for Key {
    fn from(text: &String) -> Key {
        Key::Text(text.clone())
    }
}

impl From<f64> for Key {
    fn from(number: f64) -> Key {
        if number.is_finite() { Key::Number(number) } else { Key::None }
    }
}

macro_rules! number_keys {
    ($($of:ty),*) => {$(
        impl From<$of> for Key {
            fn from(number: $of) -> Key {
                Key::from(number as f64)
            }
        }
    )*};
}

number_keys!(f32, i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);

impl<T: Into<Key>> From<Option<T>> for Key {
    fn from(of: Option<T>) -> Key {
        of.map_or(Key::None, Into::into)
    }
}

/// What a row of a table with `sift` is sorted and filtered by.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct About {
    /// What it sorts by, for each column, by the column's place.
    pub sort: Vec<Key>,
    /// What it is, for each facet, as the facet's name and the value of one of its options. A
    /// row with two tags of a facet is in both of its options.
    pub tags: Vec<(String, String)>,
    /// What a search finds it by, in any case.
    pub text: String,
}

impl About {
    pub fn new() -> About {
        About::default()
    }

    /// What it sorts by in the next column.
    pub fn sort(mut self, key: impl Into<Key>) -> About {
        self.sort.push(key.into());
        self
    }

    pub fn tag(mut self, facet: impl Into<String>, value: impl Into<String>) -> About {
        self.tags.push((facet.into(), value.into()));
        self
    }

    pub fn text(mut self, text: impl Into<String>) -> About {
        self.text = text.into();
        self
    }
}

/// What the rows of a table with `sift` can be filtered by: a row of tabs, one for each
/// option, with how many rows each has.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facet {
    /// What the query of the URL calls it, and what the rows' tags name. A facet with no name,
    /// a name with a `.` in it, `sort`, `q`, or the name of a facet before it is not drawn.
    pub name: String,
    /// What it is, for screen readers.
    pub label: String,
    pub options: Vec<Opt>,
    /// With text, a tab first for all the rows, which says this.
    pub any: Option<String>,
    /// Whether the reader can choose more than one option. A row is then shown if it has any
    /// of them.
    pub many: bool,
    /// What is chosen when the URL says nothing: an option's value, or with `many` values
    /// with `,` between. Without it nothing is chosen, which shows all the rows. With `many`,
    /// the URL says what is added to it and taken from it.
    pub default: Option<String>,
}

/// One option of a facet. A facet of one option and no `any` is drawn as one chip, which
/// turns the option on and off.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opt {
    /// What the rows' tags and the query of the URL call it. An option with no value, a value
    /// with a `,` in it, `*`, a value starting with `+`, `-` or a space, or the value of an
    /// option before it is not drawn.
    pub value: String,
    pub text: String,
    /// The tab is outlined in the colour of this.
    pub state: Option<State>,
    /// What is said on hover.
    pub title: Option<String>,
}

/// A choice between views of a page. Each is a link, which is only made if it is safe
/// (`safe_href`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tab {
    pub text: String,
    pub href: String,
    pub current: bool,
    /// How what it leads to is going. Tabs with a state are drawn as a row of chips, each
    /// outlined in the colour of its state.
    pub state: Option<State>,
    /// How many there are of what it leads to, shown after the text in brackets.
    pub count: Option<String>,
    /// What is said on hover.
    pub title: Option<String>,
    /// The state in words, for readers who do not see its colour.
    pub said: Option<String>,
    /// The share that passed of what it leads to. A row of tabs where any has a rate is
    /// drawn filled, each in the colour of its rate. A tab for all of them has `Rate::All`.
    pub rate: Option<Rate>,
    /// With a key, the count flashes when it changes. A key starts with the plugin's name
    /// and a `/`.
    pub flash: Option<String>,
    /// What a day or month in a strip shows by its colour, for its flash: it flashes when this
    /// changes. Without it, it flashes when its title changes.
    pub shows: Option<String>,
}

/// A small link in the header of every page, which says how something is going.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    /// Where it goes. The link is only made if it is safe (`safe_href`).
    pub href: String,
    /// What is said on hover.
    pub title: String,
    /// What it is the status of.
    pub label: String,
    /// How it is going, with that in words, once it is known. `Quiet` is drawn plain.
    pub state: Option<(State, String)>,
    /// Whose it is: their login. With none nothing is drawn, but the flash key still notes
    /// that there is nobody, so that whoever is next flashes.
    pub person: String,
    /// With a key, it flashes when the person changes. A key starts with the plugin's name.
    pub flash: Option<String>,
}

/// One thing in a `Fold`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// Its first line.
    pub head: View,
    /// Secondary lines under it.
    pub lines: Vec<String>,
    /// Output or an error message, shown as preformatted text.
    pub message: Option<String>,
}

/// A list folded under a summary, for what may be long.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fold {
    /// The core remembers whether a fold with a key is open, while the page is shown, so it
    /// stays open when the page is drawn again. Without a key it closes when it is drawn again. Keys are shared by every plugin on the page,
    /// so a key starts with the plugin's name and a `/`, and is unique after that.
    pub key: Option<String>,
    pub summary: String,
    /// `Failed` draws the summary as a failure. The other tones are drawn plain.
    pub tone: Tone,
    pub items: Vec<Item>,
    /// Said last, if the list is not all there is.
    pub more: Option<String>,
}

/// When something on a calendar is, as of today.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum When {
    Past,
    Now,
    #[default]
    Coming,
}

/// A day of a week of a calendar. `text` is its number, and `title` says the day in full.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Day {
    pub text: String,
    pub title: String,
    pub today: bool,
    /// Whether it is a day of another month than the calendar's.
    pub other: bool,
}

/// Something that lasts some days of a week of a calendar, drawn under them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Span {
    /// The first of its days: 1 is the first day of the week, and 7 the last.
    pub from: u8,
    /// How many days it lasts. What is past the end of the week is not drawn.
    pub days: u8,
    pub of: View,
    /// What is said of it on hover.
    pub title: String,
    /// It in words, for those who cannot see which days it is under.
    pub said: String,
    pub when: When,
    /// Which of the site's hues it is in, from 1. The stylesheet has eight. None is no hue.
    pub hue: Option<u8>,
    /// Whether it is marked as not what was planned.
    pub marked: bool,
}

/// A week of a calendar: seven days, and what lasts some of them.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Week {
    pub days: Vec<Day>,
    pub spans: Vec<Span>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Node {
    Text(String),
    /// Secondary text.
    Muted(String),
    /// A small outlined label, with what is said on hover.
    Tag {
        #[serde(default)]
        text: String,
        #[serde(default)]
        title: String,
        /// Its colour, as six hex digits such as `2da44e`, as a label's is. The tag is filled
        /// with it, written in dark or light text, whichever can be read on it
        /// (`labels::ink`), and outlined in a mix of the two. Any other value is not used.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    /// Output or an error message, shown as preformatted text.
    Message(String),
    Link(Link),
    /// A link to a commit on the forge. Without a safe `href` only the sha is shown.
    Commit {
        #[serde(default)]
        href: String,
        #[serde(default)]
        sha: String,
    },
    /// A link to a run on the forge. Without a safe `href` nothing is shown.
    Run {
        #[serde(default)]
        href: String,
    },
    /// Someone, by their login, linked to them on the forge with their picture.
    Person(String),
    /// Text that matters more than the text around it.
    Strong(String),
    /// Nodes that matter more than those around them, drawn bold: their text, links and ids.
    /// What has a weight of its own, such as the head of a table, keeps it. They are drawn in
    /// the line if each of them is (`Node::is_inline`), and as a block if not.
    Bold(View),
    /// A small dot before something, in the colour of how it went. `why` says it in words.
    Mark {
        #[serde(default)]
        state: State,
        #[serde(default)]
        why: String,
    },
    /// A few words in the colour of how something is going.
    Said {
        #[serde(default)]
        text: String,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        state: State,
    },
    /// How far something is, as a small bar in the colour of how it is going, with words after
    /// it. The bar is filled as far as `value` is of `most` (`filled`). It is not said to a
    /// screen reader, so `text` has to say how far it is, or that it is late. Without a `text`
    /// it is said as a percentage. It does not move by itself: a plugin that shows how far
    /// something is in time reads `crusti/minute`, and is then asked for its view each minute.
    Progress {
        #[serde(default)]
        text: String,
        #[serde(default, deserialize_with = "number")]
        value: f64,
        #[serde(default, deserialize_with = "number")]
        most: f64,
        #[serde(default)]
        state: State,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
    },
    /// A strip of days. Each is a tab: its text is the day, and it is coloured by its rate.
    /// With a flash key, a day flashes when its title changes.
    Days(Vec<Tab>),
    /// A strip of months, drawn as a strip of days is, with wider cells.
    Months(Vec<Tab>),
    Grid(Grid),
    /// A rate, picked out in its colour, as in a headline. With a flash key it flashes when
    /// its text changes.
    Rate {
        #[serde(default)]
        text: String,
        #[serde(default)]
        rate: Rate,
        #[serde(default)]
        flash: Option<String>,
    },
    /// A row of small squares, each coloured by how something went.
    Dots(Vec<Dot>),
    /// A row of controls that filter what is under them. `query` is what they are set to, as
    /// the query of the page's URL, and is put on the row as `data-filtered`.
    Filters {
        #[serde(default)]
        controls: Vec<Control>,
        #[serde(default)]
        query: String,
    },
    /// How many of a list are shown, with buttons to show more. A button sends the action
    /// with the number to show as `value`: `step` more, or null for all of them. All means
    /// all there come to be, so a list showing all still does when more arrive. `shown` may
    /// be more than `of`. There are no
    /// buttons when all are shown, or when there is no action: the line then says that all
    /// are shown. A `step` of 0 is taken as 1.
    More {
        #[serde(default)]
        shown: usize,
        #[serde(default)]
        of: usize,
        #[serde(default)]
        step: usize,
        #[serde(default)]
        act: Option<Action>,
    },
    /// A line of its own, inside a table cell or a paragraph.
    Line(View),
    /// Things side by side on one line. If there is no room the first is cut short and the
    /// rest stay in view.
    Fit(View),
    /// A part of a page, named for the site's stylesheet. `name` is a word of lowercase
    /// letters, digits and `-`.
    Section {
        #[serde(default)]
        name: String,
        #[serde(default)]
        of: View,
    },
    /// What is picked out in a headline.
    Badge(View),
    /// The line that sums up a page.
    Headline(View),
    /// A paragraph of secondary text that is more than text.
    About(View),
    Tabs(Vec<Tab>),
    Status(Status),
    /// Several nodes in one place. The nodes after it keep their places when it grows or
    /// shrinks, so what is after it is not drawn again.
    Group(View),
    /// The title of a page.
    Title {
        #[serde(default)]
        text: String,
        #[serde(default)]
        code: bool,
        /// A last part of the title, after a `:`, that is a literal name, such as a branch,
        /// whether or not the title is `code`. One that is empty or only spaces is none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        literal: Option<String>,
    },
    Heading {
        #[serde(default)]
        text: String,
        #[serde(default)]
        tone: Tone,
        /// How what the heading heads is going, drawn as a square before it, with `why` said on
        /// hover and to a screen reader, or without a `why`, what the state is (`State::words`).
        /// A core that does not support it draws the heading alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<State>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
        /// Where the heading links to. A core that does not support it draws plain text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        href: Option<String>,
    },
    /// A paragraph of secondary text.
    Note {
        #[serde(default)]
        text: String,
        #[serde(default)]
        tone: Tone,
    },
    /// That something is being fetched.
    Fetching(String),
    Table(Table),
    /// A small bar chart for a table row. `most` is the top of the scale, which rows share.
    Bars {
        #[serde(default)]
        name: String,
        #[serde(default)]
        points: Vec<Point>,
        #[serde(default, deserialize_with = "number")]
        most: f64,
    },
    /// A line chart of rates out of 100, with labels under the points at these indexes, and
    /// the rates it is compared with (`marks`) drawn across it.
    Trend {
        #[serde(default)]
        name: String,
        #[serde(default)]
        points: Vec<Point>,
        #[serde(default)]
        labels: Vec<(usize, String)>,
        #[serde(default)]
        marks: Vec<Mark>,
    },
    /// A column chart, with labels under the points at these indexes.
    Columns {
        #[serde(default)]
        name: String,
        #[serde(default)]
        points: Vec<Point>,
        #[serde(default)]
        labels: Vec<(usize, String)>,
    },
    Fold(Fold),
    /// A title between a link to what is before it and a link to what is after it, as a
    /// month has. Each link is where it goes and what it is called, and is only made if it is
    /// safe (`safe_href`).
    Steps {
        #[serde(default)]
        title: String,
        #[serde(default)]
        before: Option<(String, String)>,
        #[serde(default)]
        after: Option<(String, String)>,
    },
    /// A calendar: weeks under the names of their days, each week from a Sunday.
    Calendar(Vec<Week>),
    /// A button that saves a file the plugin builds. Pressing it asks the plugin the action's
    /// request, which the plugin lists in `takes`, and the plugin answers with the file
    /// (`file::Saved`). The button says it is preparing the file until then, and why there is
    /// none if there is not. An action not named for the plugin, or not in its `takes`, is
    /// drawn disabled. A download with no text says "Download". The plugin may be asked the
    /// request more than once for one press, so answering it should change nothing.
    Download {
        #[serde(default)]
        text: String,
        /// What is said on hover.
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        act: Action,
    },
    /// A button that opens a modal dialog. The dialog is open when `open` is true: the plugin
    /// decides that from the page's query, so the dialog's state is in the URL like a filter's.
    /// The button links to `href` (the page with the dialog open). Closing the dialog (its close
    /// button, Escape, or a click on the backdrop that also started on it) goes to `close` (the
    /// page without it). As the plugin is given only the page's own query, the core adds what
    /// the page's tables keep in it to both links, unless they say it (`sift::with_tables`).
    /// Opening a dialog, what is changed in it on the same path, and closing it all stay in one
    /// history entry, as the README says. The focus then goes back to the button.
    ///
    /// `href` and `close` are places on the site, as `#/…`, and the core follows nothing else: a
    /// button with no such link is drawn disabled, and a dialog with no such `close` only
    /// closes. A dialog and its button are known by their `text` and `title`, so two that say
    /// the same are taken for one: a page has one of each. Either can change while it is open. A
    /// button with no text says the title, or "Open". The dialog stays open as the plugin's views
    /// are drawn again, with what it shows changed. It is drawn above the page, so it takes no
    /// room in the line its button is in.
    Dialog {
        /// What the button says.
        #[serde(default)]
        text: String,
        /// The dialog's heading.
        #[serde(default)]
        title: String,
        /// Where the button goes.
        #[serde(default)]
        href: Option<String>,
        #[serde(default)]
        open: bool,
        /// Where closing the dialog goes.
        #[serde(default)]
        close: Option<String>,
        /// What the dialog shows. It can have any nodes.
        #[serde(default)]
        body: View,
        /// Drawn on the button, before its text.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        icon: Option<Icon>,
    },
}

impl Node {
    /// Whether the core draws this in a line of text, as a word is, and not as a block of its
    /// own, such as a paragraph or a table. Nodes that hold nodes, and are drawn in the line
    /// themselves, are in the line if all they hold is.
    pub fn is_inline(&self) -> bool {
        match self {
            Node::Text(_)
            | Node::Muted(_)
            | Node::Tag { .. }
            | Node::Link(_)
            | Node::Commit { .. }
            | Node::Run { .. }
            | Node::Person(_)
            | Node::Strong(_)
            | Node::Mark { .. }
            | Node::Said { .. }
            | Node::Progress { .. }
            | Node::Rate { .. }
            | Node::Dots(_)
            | Node::Status(_)
            | Node::Download { .. }
            // A dialog's button is in the line, and the dialog it opens is drawn above the page,
            // taking no room in it.
            | Node::Dialog { .. } => true,
            Node::Bold(of) | Node::Fit(of) | Node::Badge(of) | Node::Group(of) => of.iter().all(Node::is_inline),
            Node::Message(_)
            | Node::Days(_)
            | Node::Months(_)
            | Node::Grid(_)
            | Node::Filters { .. }
            | Node::More { .. }
            | Node::Line(_)
            | Node::Section { .. }
            | Node::Headline(_)
            | Node::About(_)
            | Node::Tabs(_)
            | Node::Title { .. }
            | Node::Heading { .. }
            | Node::Note { .. }
            | Node::Fetching(_)
            | Node::Table(_)
            | Node::Bars { .. }
            | Node::Trend { .. }
            | Node::Columns { .. }
            | Node::Fold(_)
            | Node::Steps { .. }
            | Node::Calendar(_) => false,
        }
    }
}

/// Leaves a view with only what is the plugin's own: an action is taken off a link, a row, a
/// control or a paging line, unless its name starts with the plugin's name and a `/`. A
/// download's action is then one that names nothing. The same is done to what a dialog
/// shows. The core does this to every view of a plugin, so that it cannot send another
/// plugin's messages.
pub fn own(view: &mut View, plugin: &str) {
    let named = |name: &str| name.strip_prefix(plugin).is_some_and(|rest| rest.starts_with('/'));
    for node in view {
        match node {
            Node::Link(link) => link.act = link.act.take().filter(|act| named(&act.name)),
            Node::Line(of) | Node::Fit(of) | Node::Badge(of) | Node::Headline(of) | Node::About(of) | Node::Group(of) | Node::Bold(of) | Node::Section { of, .. } => own(of, plugin),
            Node::Table(table) => {
                for pick in &mut table.picks {
                    *pick = pick.take().filter(|act| named(&act.name));
                }
                for cell in table.rows.iter_mut().flatten() {
                    if let Cell::Of(of) | Cell::Head(of) | Cell::Said { of, .. } = cell {
                        own(of, plugin);
                    }
                }
            }
            Node::More { act, .. } => *act = act.take().filter(|act| named(&act.name)),
            Node::Filters { controls, .. } => {
                for control in controls {
                    let (Control::Choice { act, .. } | Control::Text { act, .. } | Control::Check { act, .. } | Control::Button { act, .. }) = control;
                    *act = act.take().filter(|act| named(&act.name));
                }
            }
            Node::Fold(fold) => fold.items.iter_mut().for_each(|item| own(&mut item.head, plugin)),
            Node::Calendar(weeks) => weeks.iter_mut().flat_map(|week| &mut week.spans).for_each(|span| own(&mut span.of, plugin)),
            Node::Download { act, .. } if !named(&act.name) => *act = Action::default(),
            Node::Dialog { body, .. } => own(body, plugin),
            _ => {}
        }
    }
}

/// How much of a `Node::Progress` is filled, from 0 to 100: all of it if there is more than
/// `most`, and none if either number is not one that can be drawn.
pub fn filled(value: f64, most: f64) -> f64 {
    if !value.is_finite() || !most.is_finite() || most <= 0.0 {
        return 0.0;
    }
    (100.0 * (value / most)).clamp(0.0, 100.0)
}

impl Node {
    pub fn text(text: impl Into<String>) -> Node {
        Node::Text(text.into())
    }

    pub fn note(text: impl Into<String>) -> Node {
        Node::Note { text: text.into(), tone: Tone::Plain }
    }

    pub fn problem(text: impl Into<String>) -> Node {
        Node::Note { text: text.into(), tone: Tone::Problem }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_keeps_only_the_actions_of_its_plugin() {
        let link = |name: &str| Node::Link(Link { text: "a".into(), act: Some(Action { name: name.into(), args: serde_json::Value::Null }), ..Link::default() });
        let acts = |node: &Node| matches!(node, Node::Link(link) if link.act.is_some());
        let mut view = vec![
            link("junit/look"),
            link("oncall/look"),
            link("junit"),
            link("junitx/look"),
            Node::Group(vec![link("oncall/look")]),
            Node::Section { name: "x".into(), of: vec![Node::Line(vec![link("oncall/look")])] },
            Node::Table(Table { rows: vec![vec![Cell::Of(vec![link("oncall/look")]), Cell::Head(vec![link("junit/look")])]], ..Table::default() }),
            Node::Fold(Fold { items: vec![Item { head: vec![link("oncall/look")], ..Item::default() }], ..Fold::default() }),
            Node::Calendar(vec![Week { spans: vec![Span { of: vec![link("oncall/look")], ..Span::default() }], ..Week::default() }]),
        ];
        own(&mut view, "junit");
        assert_eq!(view.len(), 9);
        let Node::Calendar(weeks) = &view[8] else { panic!() };
        assert!(!acts(&weeks[0].spans[0].of[0]));
        assert!(acts(&view[0]) && !acts(&view[1]) && !acts(&view[2]) && !acts(&view[3]));
        // The links stay, without what they would send.
        assert_eq!(view[4], Node::Group(vec![Node::Link(Link { text: "a".into(), ..Link::default() })]));
        let Node::Section { of, .. } = &view[5] else { panic!() };
        assert!(matches!(&of[0], Node::Line(of) if !acts(&of[0])));
        let Node::Table(table) = &view[6] else { panic!() };
        assert!(matches!(&table.rows[0][0], Cell::Of(of) if of.len() == 1 && !acts(&of[0])));
        assert!(matches!(&table.rows[0][1], Cell::Head(of) if acts(&of[0])));
        let Node::Fold(fold) = &view[7] else { panic!() };
        assert!(!acts(&fold.items[0].head[0]));
    }

    #[test]
    fn controls_keep_only_the_actions_of_their_plugin() {
        let act = |name: &str| Some(Action { name: name.into(), args: serde_json::Value::Null });
        let choice = |name: &str| Control::Choice { label: "Job".into(), options: vec![("a".into(), "A".into())], chosen: "a".into(), act: act(name), param: None };
        let button = |name: &str| Control::Button { text: "Clear".into(), title: String::new(), act: act(name), chosen: false, hidden: true };
        let more = |name: &str| Node::More { shown: 25, of: 60, step: 25, act: act(name) };
        let text = |name: &str| Control::Text { label: "Find".into(), value: "a".into(), placeholder: String::new(), act: act(name), param: None, icon: None };
        let check = |name: &str| Control::Check { label: "Flaky".into(), checked: true, act: act(name), param: None, default: false };
        let controls = vec![choice("junit/set"), choice("crusti/commits"), button("oncall/set"), button("junit/clear"), text("junit/find"), text("oncall/find"), check("junit/flaky"), check("junitx/flaky")];
        let mut view = vec![Node::Filters { controls, query: "?job=a".into() }, more("junit/more"), more("crusti/failures")];
        let whole = view.clone();
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view);
        own(&mut view, "junit");
        let Node::Filters { controls, .. } = &view[0] else { panic!() };
        let acts: Vec<bool> = controls
            .iter()
            .map(|control| matches!(control, Control::Choice { act: Some(_), .. } | Control::Button { act: Some(_), .. } | Control::Text { act: Some(_), .. } | Control::Check { act: Some(_), .. }))
            .collect();
        // The controls stay, without what they would send.
        assert_eq!(acts, [true, false, false, true, true, false, true, false]);
        assert_eq!(view[1], whole[1]);
        assert_eq!(view[2], Node::More { shown: 25, of: 60, step: 25, act: None });
    }

    #[test]
    fn a_control_with_fields_missing_is_still_read() {
        let view: View = serde_json::from_str(r#"[{"More":{"shown":5,"of":9}},{"Filters":{}},{"Filters":{"controls":[{"Choice":{}},{"Button":{}}]}}]"#).unwrap();
        assert_eq!(view[0], Node::More { shown: 5, of: 9, step: 0, act: None });
        assert_eq!(view[1], Node::Filters { controls: Vec::new(), query: String::new() });
    }

    #[test]
    fn a_link_in_bold_keeps_only_the_actions_of_its_plugin() {
        let link = |name: &str| Node::Link(Link { act: Some(Action { name: name.into(), args: serde_json::Value::Null }), ..Link::default() });
        let mut view = vec![Node::Bold(vec![link("oncall/go"), link("junit/go")])];
        own(&mut view, "junit");
        let Node::Bold(of) = &view[0] else { panic!() };
        assert_eq!(of[0], Node::Link(Link::default()));
        assert_eq!(of[1], link("junit/go"));
    }

    #[test]
    fn the_looks_added_in_0_0_12_survive_being_serialized_and_old_pages_still_read() {
        let view = vec![
            Node::Title { text: "Shelf".into(), code: false, literal: Some("shelf/one".into()) },
            Node::Title { text: "Shelf".into(), code: true, literal: Some("shelf/one".into()) },
            Node::Title { text: "Shelf".into(), code: true, literal: Some(String::new()) },
            Node::Bold(vec![Node::Text("loud".into())]),
            Node::Link(Link { text: "abcd".into(), look: LinkLook::Id, ..Link::default() }),
            Node::Link(Link { text: "old".into(), look: LinkLook::Quiet, ..Link::default() }),
            Node::Table(Table { rows: vec![vec![Cell::Rate { text: "4 items".into(), rate: Rate::Full, title: Some("Seen 2099-01-01".into()) }]], ..Table::default() }),
        ];
        let read: View = serde_json::from_str(&serde_json::to_string(&view).unwrap()).unwrap();
        assert_eq!(read, view);
        // A title and a rate written without the new fields read as having none.
        let old: View = serde_json::from_str(r#"[{"Title":{"text":"a","code":false}},{"Table":{"rows":[[{"Rate":{"text":"1%","rate":"Low"}}]]}}]"#).unwrap();
        assert_eq!(old[0], Node::Title { text: "a".into(), code: false, literal: None });
        let Node::Table(table) = &old[1] else { panic!() };
        assert_eq!(table.rows[0][0], Cell::Rate { text: "1%".into(), rate: Rate::Low, title: None });
        // And none is not written.
        let written = serde_json::to_string(&old).unwrap();
        assert!(!written.contains("\"literal\""), "{written}");
        assert!(!written.contains("\"title\""), "{written}");
    }

    #[test]
    fn a_table_in_bold_keeps_only_the_picks_of_its_plugin() {
        let pick = |name: &str| Some(Action { name: name.into(), args: serde_json::Value::Null });
        let mut view = vec![Node::Bold(vec![Node::Table(Table { picks: vec![pick("oncall/go"), pick("junit/go")], ..Table::default() })])];
        own(&mut view, "junit");
        let Node::Bold(of) = &view[0] else { panic!() };
        let Node::Table(table) = &of[0] else { panic!() };
        assert_eq!(table.picks, vec![None, pick("junit/go")]);
    }

    #[test]
    fn a_check_with_a_param_shows_and_writes_against_its_default() {
        // Clear unless the query says: ticking it writes 1, and clearing it takes it out.
        assert!(!checked_by(None, false) && checked_by(Some("1"), false) && !checked_by(Some("0"), false) && !checked_by(Some("yes"), false));
        assert_eq!((check_value(true, false), check_value(false, false)), ("1", ""));
        // Ticked unless the query says: clearing it writes 0, and ticking it again takes it out.
        assert!(checked_by(None, true) && !checked_by(Some("0"), true) && checked_by(Some("1"), true) && checked_by(Some(""), true));
        assert_eq!((check_value(false, true), check_value(true, true)), ("0", ""));
        // The default is false when it is not written.
        let control: Control = serde_json::from_str(r#"{"Check": {"label": "Ripe", "param": "ripe"}}"#).unwrap();
        assert_eq!(control, Control::Check { label: "Ripe".into(), checked: false, act: None, param: Some("ripe".into()), default: false });
        let control = Control::Check { label: "Ripe".into(), checked: false, act: None, param: Some("ripe".into()), default: true };
        assert_eq!(serde_json::from_str::<Control>(&serde_json::to_string(&control).unwrap()).unwrap(), control);
    }

    #[test]
    fn controls_and_heads_survive_being_serialized_and_have_defaults() {
        let icon = Icon { view_box: "0 0 16 16".into(), width: 14, height: 14, paths: vec!["M0 0h16v16H0Z".into()] };
        let controls = vec![
            Control::Text { label: "Find".into(), value: "fig".into(), placeholder: "Name".into(), act: None, param: Some("find".into()), icon: Some(icon.clone()) },
            Control::Choice { label: "Size".into(), options: vec![("s".into(), "Small".into())], chosen: "s".into(), act: None, param: Some("size".into()) },
        ];
        assert_eq!(serde_json::from_str::<Vec<Control>>(&serde_json::to_string(&controls).unwrap()).unwrap(), controls);
        let control: Control = serde_json::from_str(r#"{"Text": {}}"#).unwrap();
        assert_eq!(control, Control::Text { label: String::new(), value: String::new(), placeholder: String::new(), act: None, param: None, icon: None });
        let head = Head { text: "Failed".into(), icon: Some(icon), href: Some("#/failed".into()), state: Some(State::Bad), ..Head::default() };
        assert_eq!(serde_json::from_str::<Head>(&serde_json::to_string(&head).unwrap()).unwrap(), head);
        let head: Head = serde_json::from_str(r#"{"text": "A"}"#).unwrap();
        assert_eq!((head.icon, head.href, head.state, head.sort), (None, None, None, false));
    }

    #[test]
    fn a_paged_table_says_where_its_bars_are() {
        let table: Table = serde_json::from_str(r#"{"paged": "fruit/list"}"#).unwrap();
        assert_eq!((table.bars, table.per_page), (Bars::Auto, None));
        for (bars, json) in [(Bars::Auto, "\"auto\""), (Bars::Bottom, "\"bottom\""), (Bars::Both, "\"both\"")] {
            assert_eq!(serde_json::to_string(&bars).unwrap(), json);
            assert_eq!(serde_json::from_str::<Bars>(json).unwrap(), bars);
        }
        let table = Table { paged: Some("fruit/list".into()), per_page: Some(50), bars: Bars::Both, ..Table::default() };
        assert_eq!(serde_json::from_str::<Table>(&serde_json::to_string(&table).unwrap()).unwrap(), table);
        assert!(serde_json::from_str::<Bars>("\"top\"").is_err());
    }

    #[test]
    fn a_tag_and_a_heading_say_more_only_when_they_have_it() {
        let view: View = serde_json::from_str(r##"[{"Tag": {"text": "a"}}, {"Tag": {"text": "b", "color": "2da44e"}}, {"Heading": {"text": "c", "tone": "Aside", "state": "Bad", "why": "Two failed", "href": "#/c"}}]"##).unwrap();
        assert_eq!(view[0], Node::Tag { text: "a".into(), title: String::new(), color: None });
        assert_eq!(view[1], Node::Tag { text: "b".into(), title: String::new(), color: Some("2da44e".into()) });
        assert_eq!(view[2], Node::Heading { text: "c".into(), tone: Tone::Aside, state: Some(State::Bad), why: Some("Two failed".into()), href: Some("#/c".into()) });
        // What is not there is not written.
        assert_eq!(serde_json::to_string(&view[0]).unwrap(), r#"{"Tag":{"text":"a","title":""}}"#);
        assert_eq!(serde_json::from_str::<View>(&serde_json::to_string(&view).unwrap()).unwrap(), view);
        assert_eq!([State::Good, State::Warn, State::Bad, State::Quiet].map(State::words), ["Good", "Needs a look", "Bad", "Quiet"]);
    }

    #[test]
    fn what_is_drawn_in_the_line_and_what_as_a_block() {
        let text = || Node::Text("a".into());
        let table = || Node::Table(Table::default());
        for inline in [
            text(),
            Node::Link(Link::default()),
            Node::Strong("a".into()),
            Node::Muted("a".into()),
            Node::Person("a".into()),
            Node::Download { text: String::new(), title: None, act: Action::default() },
            Node::Bold(vec![text(), Node::Link(Link::default())]),
            Node::Group(vec![Node::Fit(vec![text()]), Node::Badge(vec![text()])]),
            Node::Bold(Vec::new()),
            Node::Dialog { text: "Edit".into(), title: String::new(), href: None, open: true, close: None, body: vec![table()], icon: None },
            Node::Bold(vec![text(), Node::Dialog { text: String::new(), title: String::new(), href: None, open: false, close: None, body: Vec::new(), icon: None }]),
        ] {
            assert!(inline.is_inline(), "{inline:?}");
        }
        for block in [
            table(),
            Node::Title { text: "a".into(), code: false, literal: None },
            Node::Section { name: "a".into(), of: vec![text()] },
            Node::Line(vec![text()]),
            Node::Headline(vec![text()]),
            Node::About(vec![text()]),
            Node::Note { text: "a".into(), tone: Tone::Plain },
            Node::Fold(Fold::default()),
            Node::Fetching("a".into()),
            Node::Calendar(Vec::new()),
            // What holds a block is a block, however deep it is.
            Node::Bold(vec![text(), table()]),
            Node::Group(vec![Node::Bold(vec![Node::Fit(vec![table()])])]),
        ] {
            assert!(!block.is_inline(), "{block:?}");
        }
    }

    #[test]
    fn a_dialog_keeps_only_the_actions_of_its_plugin() {
        let act = |name: &str| Action { name: name.into(), args: serde_json::Value::Null };
        let link = |name: &str| Node::Link(Link { text: "a".into(), act: Some(act(name)), ..Link::default() });
        let download = |name: &str| Node::Download { text: "Save".into(), title: None, act: act(name) };
        let dialog = |body: View| Node::Dialog { text: "Edit".into(), title: "Edit".into(), href: None, open: true, close: None, body, icon: None };
        let mut view = vec![dialog(vec![link("junit/look"), link("oncall/look"), download("junit/save"), download("oncall/save"), dialog(vec![link("oncall/look")])])];
        own(&mut view, "junit");
        let Node::Dialog { body, .. } = &view[0] else { panic!() };
        assert_eq!(body[0], link("junit/look"));
        // What it shows stays, without what it would send.
        assert_eq!(body[1], Node::Link(Link { text: "a".into(), ..Link::default() }));
        assert_eq!(body[2], download("junit/save"));
        assert_eq!(body[3], Node::Download { text: "Save".into(), title: None, act: Action::default() });
        // A dialog in a dialog too.
        assert_eq!(body[4], dialog(vec![Node::Link(Link { text: "a".into(), ..Link::default() })]));
    }

    #[test]
    fn a_dialog_survives_being_serialized_and_has_defaults() {
        let view: View = vec![Node::Dialog {
            text: "Add a note".into(),
            title: "A note".into(),
            href: Some("#/notes?note=new".into()),
            open: true,
            close: Some("#/notes".into()),
            body: vec![Node::note("Say what changed."), Node::Download { text: String::new(), title: None, act: Action { name: "notes/save".into(), args: serde_json::json!({"id": 1}) } }],
            icon: Some(Icon { view_box: "0 0 16 16".into(), width: 14, height: 14, paths: vec!["M0 0h16v16H0Z".into()] }),
        }];
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view);
        // A field that is missing is its default.
        let view: View = serde_json::from_str(r#"[{"Dialog": {}}, {"Dialog": {"text": "Open", "open": true}}]"#).unwrap();
        assert_eq!(view[0], Node::Dialog { text: String::new(), title: String::new(), href: None, open: false, close: None, body: Vec::new(), icon: None });
        assert_eq!(view[1], Node::Dialog { text: "Open".into(), title: String::new(), href: None, open: true, close: None, body: Vec::new(), icon: None });
    }

    #[test]
    fn a_table_keeps_only_the_picks_of_its_plugin() {
        let pick = |name: &str| Some(Action { name: name.into(), args: serde_json::Value::Null });
        let mut view = vec![Node::Table(Table { picks: vec![pick("junit/pick"), pick("oncall/pick"), pick("crusti/failed"), None], ..Table::default() })];
        own(&mut view, "junit");
        let Node::Table(table) = &view[0] else { panic!() };
        // The places stay, so the rows after keep their own.
        assert_eq!(table.picks, [pick("junit/pick"), None, None, None]);
    }

    #[test]
    fn the_nodes_ci_pages_use_survive_being_serialized() {
        let tab = Tab { text: "main".into(), href: "#/2026/main".into(), rate: Some(Rate::Good), flash: Some("x".into()), shows: Some("y".into()), ..Tab::default() };
        let cell = GridCell { text: "90.0%".into(), title: "t".into(), href: Some("#/2026-11/main".into()), rate: Rate::Good, shows: Some("90.0%".into()) };
        let view: View = vec![
            Node::Tabs(vec![Tab { rate: Some(Rate::All), ..Tab::default() }, tab.clone()]),
            Node::Days(vec![tab.clone()]),
            Node::Months(vec![tab]),
            Node::Rate { text: "75.1%".into(), rate: Rate::Low, flash: Some("headline".into()) },
            Node::Dots(vec![Dot { went: Went::Failed, href: Some("https://example.com/run".into()), title: "a: failure".into() }, Dot { went: Went::None, ..Dot::default() }]),
            Node::Trend { name: "by day".into(), points: vec![Point { value: Some(50.0), tip: "half".into(), href: None }], labels: vec![(0, "01".into())], marks: vec![Mark { name: "this month 80.0%".into(), value: 80.0, class: "compare-own rate-80".into() }] },
            Node::Grid(Grid { head: vec![("Jan".into(), Some("#/2026-01".into()))], total: "2026".into(), rows: vec![GridRow { name: "main".into(), href: None, cells: vec![cell.clone()], total: cell }], current: Some(0), dots: true, flash: Some("branches".into()) }),
            Node::Link(Link { mark: Some(Marked::Forge), ..Link::default() }),
            Node::Table(Table { rows: vec![vec![Cell::Rate { text: "100%".into(), rate: Rate::Full, title: None }]], faded: vec![0], picks: vec![Some(Action { name: "crusti/failed".into(), args: serde_json::json!({ "workflow": "a" }) })], pick_title: Some("pick".into()), picked: Some(0), ..Table::default() }),
        ];
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view);
        assert_eq!((Rate::of(None), Rate::of(Some(79.9)), Rate::of(Some(80.0)), Rate::of(Some(90.0)), Rate::of(Some(100.0))), (Rate::None, Rate::Low, Rate::Fair, Rate::Good, Rate::Full));
    }

    #[test]
    fn a_link_to_the_data_is_made_only_under_an_absolute_root() {
        let data = "http://localhost:9000/data/";
        assert!(data_href("http://localhost:9000/data/oncall/rotation.ics", data));
        assert!(!data_href("http://localhost:9000/other", data));
        assert!(!data_href("http://localhost:9000/data/a b", data) && !data_href("http://localhost:9000/data/a\\b", data));
        // A root on the site lets nothing more through: `safe_href` decides those.
        for root in ["/", "", "../", "data/", "//", "http://", "http:///", "javascript:"] {
            for href in ["//evil.example/x", "/\\evil.example/x", "/a", "javascript:alert(1)", "http://evil.example/"] {
                assert!(!data_href(href, root), "{href} under {root}");
            }
        }
        // Nor does a root with no `/` at its end, which another host could start with.
        assert!(!data_href("http://localhost:9000.evil.example/", "http://localhost:9000"));
    }

    #[test]
    fn only_links_to_https_or_the_site_are_safe() {
        for safe in ["https://example.com/a?b=c:d", "https://user@example.com:8443/", "#/test/a:b", "oncall/rotation.ics", "/ci/a", "?list=x:y", ""] {
            assert!(safe_href(safe), "{safe}");
        }
        for not in ["javascript:alert(1)", " javascript:alert(1)", "java\tscript:alert(1)", "JAVASCRIPT:x", "data:text/html,x", "http://example.com/", "vbscript:x", "https:/example.com",
            "//evil.example/x", "/\\evil.example/x", "\\\\evil.example", "https://", "https:///x", "https://exa mple.com", "https://?x", "a b"] {
            assert!(!safe_href(not), "{not}");
        }
    }

    // A view written before a field was added is still read.
    #[test]
    fn a_missing_field_is_its_default() {
        let link: Link = serde_json::from_str(r##"{"text": "a", "href": "#/a"}"##).unwrap();
        assert_eq!(link, Link { href: Some("#/a".into()), text: "a".into(), ..Link::default() });
        let view: View = serde_json::from_str(r#"[{"Heading": {"text": "a"}}, {"Bars": {"points": [{"value": 1.0}]}},
            {"Table": {"rows": [[{"Count": {"text": "3"}}]]}}, {"Link": {"icon": {"paths": ["M0 0"]}}}]"#)
        .unwrap();
        assert_eq!(view[0], Node::Heading { text: "a".into(), tone: Tone::Plain, state: None, why: None, href: None });
        let view: View = serde_json::from_str(r#"[{"Mark": {"why": "failed"}}, {"Said": {"text": "Failing"}}]"#).unwrap();
        assert_eq!(view[0], Node::Mark { state: State::Quiet, why: "failed".into() });
        assert_eq!(view[1], Node::Said { text: "Failing".into(), title: None, state: State::Quiet });
        let view: View = serde_json::from_str(r#"[{"Heading": {"text": "a"}}, {"Bars": {"points": [{"value": 1.0}]}},
            {"Table": {"rows": [[{"Count": {"text": "3"}}]]}}, {"Link": {"icon": {"paths": ["M0 0"]}}}]"#)
        .unwrap();
        assert_eq!(view[1], Node::Bars { name: String::new(), points: vec![Point { value: Some(1.0), ..Point::default() }], most: 0.0 });
        let count = Cell::Count { text: "3".into(), shade: None, value: 0.0, most: 0.0 };
        assert_eq!(view[2], Node::Table(Table { rows: vec![vec![count]], ..Table::default() }));
    }

    // JSON writes a number that is not finite as `null`, which must not lose the whole view.
    #[test]
    fn a_number_written_as_null_is_read_as_0() {
        let view: View = vec![
            Node::Table(Table { rows: vec![vec![Cell::Count { text: "a".into(), shade: Some(Shade::Failed), value: f64::NAN, most: f64::INFINITY }]], ..Table::default() }),
            Node::Bars { name: "b".into(), points: vec![Point { value: Some(f64::NAN), ..Point::default() }], most: f64::NAN },
            Node::Trend { name: "t".into(), points: Vec::new(), labels: Vec::new(), marks: vec![Mark { name: "m".into(), value: f64::NEG_INFINITY, class: String::new() }] },
        ];
        let json = serde_json::to_string(&view).unwrap();
        let read: View = serde_json::from_str(&json).unwrap();
        assert_eq!(read[0], Node::Table(Table { rows: vec![vec![Cell::Count { text: "a".into(), shade: Some(Shade::Failed), value: 0.0, most: 0.0 }]], ..Table::default() }));
        assert_eq!(read[1], Node::Bars { name: "b".into(), points: vec![Point::default()], most: 0.0 });
        assert_eq!(read[2], Node::Trend { name: "t".into(), points: Vec::new(), labels: Vec::new(), marks: vec![Mark { name: "m".into(), value: 0.0, class: String::new() }] });
    }

    #[test]
    fn progress_is_filled_from_none_to_all() {
        let of = |value, most| filled(value, most);
        assert_eq!((of(0.0, 17.0), of(8.5, 17.0), of(17.0, 17.0)), (0.0, 50.0, 100.0));
        // Late, or not started yet.
        assert_eq!((of(40.0, 17.0), of(-3.0, 17.0)), (100.0, 0.0));
        // Nothing to compare with, and what is not a number.
        for (value, most) in [(5.0, 0.0), (5.0, -1.0), (0.0, 0.0), (f64::NAN, 17.0), (5.0, f64::NAN), (f64::INFINITY, 17.0), (5.0, f64::INFINITY)] {
            assert_eq!(filled(value, most), 0.0, "{value} of {most}");
        }
        assert_eq!(filled(f64::MAX, f64::MIN_POSITIVE), 100.0);
    }

    #[test]
    fn progress_survives_being_serialized() {
        let late = Node::Progress { text: "21 of usually 17 min".into(), value: 21.0, most: 17.0, state: State::Bad, title: Some("since 10:04".into()) };
        assert!(late.is_inline());
        // In a cell too, which is where most are.
        let view: View = vec![late.clone(), Node::Table(Table { rows: vec![vec![Cell::Of(vec![late])]], ..Table::default() })];
        assert_eq!(serde_json::from_str::<View>(&serde_json::to_string(&view).unwrap()).unwrap(), view);
        let view: View = serde_json::from_str(r#"[{"Progress": {}}, {"Progress": {"text": "a", "value": null, "most": null}}]"#).unwrap();
        assert_eq!(view[0], Node::Progress { text: String::new(), value: 0.0, most: 0.0, state: State::Quiet, title: None });
        assert_eq!(view[1], Node::Progress { text: "a".into(), value: 0.0, most: 0.0, state: State::Quiet, title: None });
    }

    // A view crosses from a plugin to the core as JSON.
    #[test]
    fn a_view_survives_being_serialized() {
        let view: View = vec![
            Node::Heading { text: "Failed tests".into(), tone: Tone::Failed, state: None, why: None, href: None },
            Node::Table(Table {
                look: TableLook::Trends,
                head: vec![Head::text(""), Head::number("Failed")],
                rows: vec![vec![
                    Cell::Of(vec![Node::Link(Link { href: Some("#/test/a:b".into()), text: "//a:b".into(), look: LinkLook::Code, ..Link::default() })]),
                    Cell::Count { text: "3".into(), shade: Some(Shade::Failed), value: 3.0, most: 3.0 },
                    Cell::Of(vec![Node::Bars { name: "by week".into(), points: vec![Point { value: Some(1.0), tip: "one".into(), href: None }], most: 1.0 }]),
                ]],
                current: Some(0),
                paged: Some("junit/t".into()),
                ..Table::default()
            }),
            Node::Section {
                name: "tasks".into(),
                of: vec![
                    Node::Tabs(vec![Tab { text: "Triage".into(), state: Some(State::Bad), count: Some("2".into()), flash: Some("oncall/t".into()), ..Tab::default() }]),
                    Node::About(vec![Node::text("a "), Node::Strong("b".into())]),
                    Node::Table(Table {
                        look: TableLook::Wide,
                        head: vec![Head { text: "Age".into(), name: "age".into(), title: Some("since".into()), ..Head::default() }],
                        rows: vec![vec![Cell::Said {
                            of: vec![Node::Line(vec![
                                Node::Mark { state: State::Warn, why: "failed".into() },
                                Node::Said { text: "Failing".into(), title: None, state: State::Quiet },
                                Node::Fit(vec![Node::Link(Link {
                                    mark: Some(Marked::Pull),
                                    look: LinkLook::Beside,
                                    act: Some(Action { name: "oncall/look".into(), args: serde_json::json!({"key": "1@abc"}) }),
                                    locked: Some("why".into()),
                                    ..Link::default()
                                })]),
                            ])],
                            title: Some("2 days".into()),
                            step: Some(2),
                            head: false,
                        }]],
                        name: "tasks triage".into(),
                        flash: Some("oncall/tasks".into()),
                        keys: vec![("#1".into(), u64::MAX)],
                        empty: Some("Nothing to do.".into()),
                        ..Table::default()
                    }),
                ],
            },
            Node::Headline(vec![Node::Badge(vec![Node::Person("someone".into())]), Node::text(" is on-call.")]),
            Node::Status(Status { state: Some((State::Warn, "something is due soon".into())), ..Status::default() }),
            Node::Group(vec![Node::problem("a"), Node::note("b")]),
            Node::Fold(Fold { key: Some("junit/k".into()), summary: "1 failed".into(), tone: Tone::Failed, items: vec![Item::default()], more: None }),
        ];
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view);
    }
}
