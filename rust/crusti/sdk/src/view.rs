//! What a plugin asks the core to show.
//!
//! A plugin does not draw. It returns a `View`: plain data that names components the core
//! has. The core renders it (`app::render`), so every plugin looks like the rest of the site.
//! A `View` crosses from the plugin to the core as JSON.
//!
//! Nothing here touches the browser, so a plugin's views are tested natively.
//!
//! A view is not only read. A link can carry an `Action`: a message the core sends to the
//! plugin when the reader follows the link. The plugin answers by changing what it keeps
//! (`app::store`), and the core then asks it for its view again.
//!
//! Links are only made to `https://`, to somewhere on the site (`safe_href`), or to the site's
//! own data, wherever its configuration says that is. Numbers
//! must be finite: JSON has no NaN or infinity. A field that is missing from the JSON is its
//! default, so a plugin built before a field was added is still read.

use serde::{Deserialize, Serialize};

/// A point of a chart, such as a week: its value, if there is one, what is said of it on
/// hover, and where it links to, if anywhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    pub value: Option<f64>,
    pub tip: String,
    pub href: Option<String>,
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

/// A message to a plugin. The core sends it when the reader does what carries it, such as
/// following a link. `name` starts with a plugin's name and a `/`, and the core sends it to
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
        #[serde(default)]
        value: f64,
        #[serde(default)]
        most: f64,
    },
    /// Secondary text.
    Muted(String),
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
    /// With a key, only the first rows are shown, with buttons to show more. The core
    /// remembers how many are shown while the page is. A key starts with the plugin's name and
    /// a `/`.
    pub paged: Option<String>,
    /// Names the table for the site's stylesheet, as classes. Words of lowercase letters,
    /// digits and `-`, with spaces between.
    pub name: String,
    /// With a key, a row flashes when it is new or changed since the data was last updated.
    /// `keys` then has, for each row, what the row is known by and a fingerprint of what it
    /// shows. A key starts with the plugin's name and a `/`.
    pub flash: Option<String>,
    pub keys: Vec<(String, u64)>,
    /// What is said in place of the table when it has no rows.
    pub empty: Option<String>,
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
    /// With a key, the count flashes when it changes. A key starts with the plugin's name
    /// and a `/`.
    pub flash: Option<String>,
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
    },
    Heading {
        #[serde(default)]
        text: String,
        #[serde(default)]
        tone: Tone,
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
        #[serde(default)]
        most: f64,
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
}

/// Leaves a view with only what is the plugin's own: an action is taken off a link, unless
/// its name starts with the plugin's name and a `/`. The core does this to every view of a
/// plugin, so that it cannot send another plugin's messages.
pub fn own(view: &mut View, plugin: &str) {
    let named = |name: &str| name.strip_prefix(plugin).is_some_and(|rest| rest.starts_with('/'));
    for node in view {
        match node {
            Node::Link(link) => link.act = link.act.take().filter(|act| named(&act.name)),
            Node::Line(of) | Node::Fit(of) | Node::Badge(of) | Node::Headline(of) | Node::About(of) | Node::Group(of) | Node::Section { of, .. } => own(of, plugin),
            Node::Table(table) => {
                for cell in table.rows.iter_mut().flatten() {
                    if let Cell::Of(of) | Cell::Head(of) | Cell::Said { of, .. } = cell {
                        own(of, plugin);
                    }
                }
            }
            Node::Fold(fold) => fold.items.iter_mut().for_each(|item| own(&mut item.head, plugin)),
            Node::Calendar(weeks) => weeks.iter_mut().flat_map(|week| &mut week.spans).for_each(|span| own(&mut span.of, plugin)),
            _ => {}
        }
    }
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
        assert_eq!(view[0], Node::Heading { text: "a".into(), tone: Tone::Plain });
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

    // A view crosses from a plugin to the core as JSON.
    #[test]
    fn a_view_survives_being_serialized() {
        let view: View = vec![
            Node::Heading { text: "Failed tests".into(), tone: Tone::Failed },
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
