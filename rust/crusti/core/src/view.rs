//! What a plugin asks the core to show.
//!
//! A plugin does not draw. It returns a `View`: plain data that names components the core
//! has. The core renders it (`app::render`), so every plugin looks like the rest of the site.
//! The one exception is `Node::Widget`, which a plugin draws itself. A `View` is serializable, so a plugin that is
//! not built with the site can return one too.
//!
//! Nothing here touches the browser, so a plugin's views are tested natively.
//!
//! Links are only made to `https://`, to somewhere on the site (`safe_href`), or to the site's
//! own data, wherever its configuration says that is. Numbers
//! must be finite: JSON has no NaN or infinity. A field that is missing from the JSON is its
//! default, so a plugin built before a field was added is still read.

use crate::chart::Point;
use serde::{Deserialize, Serialize};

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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    Good,
    Warn,
    Bad,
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
}

/// A column heading.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Head {
    pub text: String,
    /// Whether the column holds numbers, which are right-aligned.
    pub number: bool,
}

impl Head {
    pub fn text(text: &str) -> Head {
        Head { text: text.into(), number: false }
    }

    pub fn number(text: &str) -> Head {
        Head { text: text.into(), number: true }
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
}

/// A choice between views of a page. Each is a link, which is only made if it is safe
/// (`safe_href`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tab {
    pub text: String,
    pub href: String,
    pub current: bool,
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
    /// How it is going, with that in words, once it is known.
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
    /// What is picked out in a headline.
    Badge(View),
    /// The line that sums up a page.
    Headline(View),
    /// A paragraph of secondary text that is more than text.
    About(View),
    Tabs(Vec<Tab>),
    Status(Status),
    /// Several nodes in one place. The nodes after it keep their places when it grows or
    /// shrinks, so a widget after it is not drawn again.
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
    /// Something the plugin draws itself, for what the components above cannot express. `name`
    /// is one of the widgets the plugin registered, and `args` is passed to it. A plugin that
    /// uses this carries its own drawing code. The widget is drawn again only when its name,
    /// its arguments or its place in the view change, so it can keep state of its own.
    Widget {
        #[serde(default)]
        name: String,
        #[serde(default)]
        args: serde_json::Value,
    },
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
        let view: View = serde_json::from_str(r#"[{"Heading": {"text": "a"}}, {"Widget": {"name": "x/y"}}, {"Bars": {"points": [{"value": 1.0}]}},
            {"Table": {"rows": [[{"Count": {"text": "3"}}]]}}, {"Link": {"icon": {"paths": ["M0 0"]}}}]"#)
        .unwrap();
        assert_eq!(view[0], Node::Heading { text: "a".into(), tone: Tone::Plain });
        assert_eq!(view[1], Node::Widget { name: "x/y".into(), args: serde_json::Value::Null });
        assert_eq!(view[2], Node::Bars { name: String::new(), points: vec![Point { value: Some(1.0), ..Point::default() }], most: 0.0 });
        let count = Cell::Count { text: "3".into(), shade: None, value: 0.0, most: 0.0 };
        assert_eq!(view[3], Node::Table(Table { rows: vec![vec![count]], ..Table::default() }));
    }

    // A view crosses to a plugin that is not built with the site as JSON.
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
            }),
            Node::Headline(vec![Node::Badge(vec![Node::Person("someone".into())]), Node::text(" is on-call.")]),
            Node::Status(Status { state: Some((State::Warn, "something is due soon".into())), ..Status::default() }),
            Node::Group(vec![Node::problem("a"), Node::note("b")]),
            Node::Fold(Fold { key: Some("junit/k".into()), summary: "1 failed".into(), tone: Tone::Failed, items: vec![Item::default()], more: None }),
            Node::Widget { name: "oncall/calendar".into(), args: serde_json::json!({"month": "2026-12"}) },
        ];
        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<View>(&json).unwrap(), view);
    }
}
