//! How the core sorts, filters and searches a table with `sift` (`view::Table`), and the query
//! of the URL it keeps that in.
//!
//! What the reader chose is in the query of the fragment, under the table's key:
//! `<key>.sort=-name` sorts by the column `name` the other way, `<key>.<facet>=a,b` chooses the
//! options `a` and `b` of a facet, and `<key>.q=text` is what was searched for. A facet that
//! the query does not name has its default. `<key>.<facet>=*` chooses all of a facet's
//! options, whatever its default. A facet with `many` and a default is written as what is
//! added to its default and taken from it, `+a,-b`. What the query says that the table does
//! not have is not taken.
//!
//! A name in the query with a `.` in it is a table's, and the others are the page's. Changing
//! only a table's is not going to another page: the core sifts the table again where it is,
//! and does not ask the plugin again. A plugin is not given the tables' names in its page's
//! query (`slot::Page::query`), as what it would show from them would not be asked for again
//! when they change. The core sifts a table with a `Sieve`. Nothing here touches the browser,
//! so all of it is tested natively.

use crate::route;
use crate::view::{Action, Facet, Key, Opt, Tab, Table};
use std::cmp::Ordering;

/// What all of a facet is chosen by in the query, in place of its options.
const ALL: &str = "*";

/// What the reader chose of a table: how it is sorted, what of each facet, and what they
/// searched for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sift {
    /// The name of the column sorted by, and whether it is sorted the other way, down. None
    /// when the query says nothing.
    pub sort: Option<(String, bool)>,
    /// The values chosen of each facet, by its name, in the order of the facets, with each
    /// facet's default where the query says nothing of it. None chosen shows all the rows.
    pub facets: Vec<(String, Vec<String>)>,
    /// What was searched for, without spaces at its ends.
    pub q: String,
}

/// What a table with `key` is sifted by, as the URL's fragment `hash` says. The facets that
/// cannot be used are left out (`view::Facet`), and a key that cannot be used has nothing
/// chosen. The sort is as the query says: the core takes it only if the column can be sorted
/// by.
pub fn state(hash: &str, key: &str, facets: &[Facet]) -> Sift {
    if !named(key) {
        return Sift::default();
    }
    let query = route::query(hash);
    let said = |name: &str| {
        let name = param(key, name);
        query.iter().find(|(at, _)| *at == name).map(|(_, value)| value.as_str())
    };
    let sort = said("sort").map(|said| match said.strip_prefix('-') {
        Some(name) => (name.to_string(), true),
        None => (said.to_string(), false),
    });
    Sift {
        sort: sort.filter(|(name, _)| !name.is_empty()),
        facets: usable(facets).iter().map(|facet| (facet.name.clone(), chosen(facet, said(&facet.name)))).collect(),
        q: said("q").unwrap_or_default().trim().to_string(),
    }
}

/// The fragment without what any table keeps in its query: where the page is, and what the
/// page itself is filtered by, written the same way however the fragment was. Two fragments
/// with the same page are the same view of it, whatever the tables on it chose.
pub fn page(hash: &str) -> String {
    let path = hash.split_once('?').map_or(hash, |(path, _)| path);
    let path = if path.is_empty() || path == "#" { "#/" } else { path };
    let query = route::query(hash);
    let own: Vec<(&str, String)> = query.iter().filter(|(name, _)| !name.contains('.')).map(|(name, value)| (name.as_str(), value.clone())).collect();
    route::with_query(path, &own)
}

/// A page's query without what tables keep in it, which is what a plugin is given.
pub fn own_query(query: Vec<(String, String)>) -> Vec<(String, String)> {
    query.into_iter().filter(|(name, _)| !name.contains('.')).collect()
}

/// The fragment with what a table with `key` searched for set to `q`.
pub fn search_href(hash: &str, key: &str, q: &str) -> String {
    route::with_params(hash, &[(&param(key, "q"), q.trim().to_string())])
}

/// The name in the query of what a table with `key` keeps.
fn param(key: &str, name: &str) -> String {
    format!("{key}.{name}")
}

/// Whether a key or a name can be in the query: it is not empty, and has no `.`, which is
/// what is between them, and nothing that cannot be seen.
fn named(name: &str) -> bool {
    !name.is_empty() && !name.contains(|c: char| c == '.' || c.is_control())
}

/// Whether an option's value can be in the query, among others: it is not empty, has no `,`,
/// which is between values, is not `*`, which is all of them, and does not start with `+` or
/// `-`, which say what is added to a default and taken from it, or with a space, which is how
/// a `+` that was not encoded is read.
fn valued(value: &str) -> bool {
    !value.is_empty() && value != ALL && !value.contains(',') && !value.starts_with(['+', '-']) && !value.starts_with(char::is_whitespace) && !value.chars().any(char::is_control)
}

/// The facets that can be used, with the options of each that can. A facet must be named
/// (`named`), not `sort` or `q`, which the query has for other things, and not named as one
/// before it. An option must have a value (`valued`) that no option before it has.
fn usable(facets: &[Facet]) -> Vec<Facet> {
    let mut used: Vec<Facet> = Vec::new();
    for facet in facets {
        if !named(&facet.name) || facet.name == "sort" || facet.name == "q" || used.iter().any(|other| other.name == facet.name) {
            continue;
        }
        let mut options: Vec<Opt> = Vec::new();
        for option in &facet.options {
            if valued(&option.value) && !options.iter().any(|other| other.value == option.value) {
                options.push(option.clone());
            }
        }
        used.push(Facet { options, ..facet.clone() });
    }
    used
}

/// The values of a facet's options that are among `values`, in the order of the options.
/// Without `many`, only the first.
fn pick<'a>(facet: &Facet, values: impl Iterator<Item = &'a str> + Clone) -> Vec<String> {
    let mut picked: Vec<String> = facet.options.iter().map(|option| &option.value).filter(|value| values.clone().any(|said| said == value.as_str())).cloned().collect();
    if !facet.many {
        picked.truncate(1);
    }
    picked
}

/// What is chosen of a facet when the query says nothing of it.
fn defaults(facet: &Facet) -> Vec<String> {
    pick(facet, facet.default.as_deref().unwrap_or_default().split(','))
}

/// Whether a list says what is added to a default and taken from it. A `+` that was not
/// encoded is read as a space.
fn marked(list: &str) -> bool {
    list.split(',').any(|value| value.starts_with(['+', '-', ' ']))
}

/// What is chosen of a facet, as the query says. If it says nothing, or nothing the facet has,
/// its default. With `many`, `+a,-b` is its default with `a` and without `b`.
fn chosen(facet: &Facet, said: Option<&str>) -> Vec<String> {
    match said {
        None => defaults(facet),
        Some(ALL) => Vec::new(),
        Some(said) if facet.many && marked(said) => {
            let mut chosen = defaults(facet);
            for value in said.split(',') {
                match value.strip_prefix('-') {
                    Some(value) => chosen.retain(|at| at != value),
                    None => chosen.push(value.trim_start_matches(['+', ' ']).to_string()),
                }
            }
            pick(facet, chosen.iter().map(String::as_str))
        }
        Some(said) => Some(pick(facet, said.split(','))).filter(|picked| !picked.is_empty()).unwrap_or_else(|| defaults(facet)),
    }
}

/// What a row sorts by in a column. Text is compared without its case, and then as it is,
/// so that the order is the same each time.
#[derive(Clone, Debug, Default)]
enum Sort {
    #[default]
    None,
    Number(f64),
    Text(String, String),
}

impl From<Key> for Sort {
    fn from(key: Key) -> Sort {
        match key {
            Key::None => Sort::None,
            Key::Number(number) if number.is_finite() => Sort::Number(number),
            Key::Number(_) => Sort::None,
            Key::Text(text) => Sort::Text(text.to_lowercase(), text),
        }
    }
}

/// How two keys are in order, up or down. None is last either way.
fn compare(a: &Sort, b: &Sort, down: bool) -> Ordering {
    let order = match (a, b) {
        (Sort::None, Sort::None) => return Ordering::Equal,
        (Sort::None, _) => return Ordering::Greater,
        (_, Sort::None) => return Ordering::Less,
        (Sort::Number(a), Sort::Number(b)) => a.total_cmp(b),
        (Sort::Text(a, was), Sort::Text(b, other)) => a.cmp(b).then_with(|| was.cmp(other)),
        (Sort::Number(_), Sort::Text(..)) => Ordering::Less,
        (Sort::Text(..), Sort::Number(_)) => Ordering::Greater,
    };
    if down { order.reverse() } else { order }
}

/// What a table looks like once it is sifted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sifted {
    /// The places of the rows that are left, in the order they are shown.
    pub rows: Vec<usize>,
    /// The column sorted by, by its place, and whether down.
    pub sort: Option<(usize, bool)>,
    /// For each facet: how many rows all of its options would leave, then how many each option
    /// would, with the other facets and the search as they are.
    pub counts: Vec<(usize, Vec<usize>)>,
    /// What it is sifted by.
    pub state: Sift,
}

/// A row, as it is sifted.
#[derive(Clone, Debug, Default)]
struct Row {
    sort: Vec<Sort>,
    tags: Vec<(String, String)>,
    /// What a search finds it by, in lowercase.
    text: String,
}

/// What the core sifts a table with: what the table says it is sorted and filtered by, with
/// the text of each row in lowercase, once.
#[derive(Clone, Debug, Default)]
pub struct Sieve {
    key: String,
    /// The name of each column, whether it can be sorted by, and whether it holds numbers.
    columns: Vec<(String, bool, bool)>,
    rows: Vec<Row>,
    facets: Vec<Facet>,
    order: Option<(usize, bool)>,
    /// Whether it has a search box. Without one, what the query says is searched for is not.
    searches: bool,
}

impl Sieve {
    /// The sieve of a table, if it has `sift` with a key that can be in the query (`named`).
    pub fn new(table: &Table) -> Option<Sieve> {
        let key = table.sift.clone().filter(|key| named(key))?;
        let sorts = |name: &str| named(name) && !name.starts_with('-');
        let columns: Vec<(String, bool, bool)> = table.head.iter().map(|head| (head.name.clone(), head.sort && sorts(&head.name), head.number)).collect();
        let rows = (0..table.rows.len())
            .map(|at| {
                let about = table.about.get(at).cloned().unwrap_or_default();
                Row { sort: about.sort.into_iter().map(Sort::from).collect(), tags: about.tags, text: about.text.to_lowercase() }
            })
            .collect();
        let order = table.order.as_deref().and_then(|order| {
            let (name, down) = order.strip_prefix('-').map_or((order, false), |name| (name, true));
            columns.iter().position(|(at, ..)| sorts(at) && at == name).map(|at| (at, down))
        });
        Some(Sieve { key, columns, rows, facets: usable(&table.facets), order, searches: table.search.is_some() })
    }

    pub fn key(&self) -> &str {
        &self.key
    }

    /// The facets that are drawn, with the options that are (`usable`).
    pub fn facets(&self) -> &[Facet] {
        &self.facets
    }

    /// Whether the reader can sort by a column, by its place.
    pub fn sorts(&self, column: usize) -> bool {
        self.columns.get(column).is_some_and(|(_, sorts, _)| *sorts)
    }

    /// What the table is sifted by, as the fragment says, of what it has: a sort by a column
    /// that cannot be sorted by and a search of a table without a search box are not taken.
    pub fn state(&self, hash: &str) -> Sift {
        let mut state = state(hash, &self.key, &self.facets);
        state.sort = state.sort.filter(|(name, _)| self.columns.iter().any(|(at, sorts, _)| *sorts && at == name));
        if !self.searches {
            state.q = String::new();
        }
        state
    }

    /// Whether it has a search box.
    pub fn searches(&self) -> bool {
        self.searches
    }

    /// The rows that are left, in order, and the counts of the facets' options.
    pub fn sift(&self, state: &Sift) -> Sifted {
        // Each word is found anywhere in the text.
        let words: Vec<String> = state.q.split_whitespace().map(str::to_lowercase).collect();
        let chosen = |facet: &Facet| state.facets.iter().find(|(name, _)| *name == facet.name).map_or(&[][..], |(_, values)| values.as_slice());
        let tagged = |row: &Row, facet: &Facet, value: &str| row.tags.iter().any(|(name, tag)| *name == facet.name && tag == value);
        let mut counts: Vec<(usize, Vec<usize>)> = self.facets.iter().map(|facet| (0, vec![0; facet.options.len()])).collect();
        let mut rows = Vec::new();
        for (at, row) in self.rows.iter().enumerate() {
            if !words.iter().all(|word| row.text.contains(word.as_str())) {
                continue;
            }
            let fits: Vec<bool> = self.facets.iter().map(|facet| chosen(facet).is_empty() || chosen(facet).iter().any(|value| tagged(row, facet, value))).collect();
            let misses = fits.iter().filter(|fits| !**fits).count();
            if misses == 0 {
                rows.push(at);
            }
            // A facet's options are counted with every other facet as it is.
            for (place, facet) in self.facets.iter().enumerate() {
                if misses > usize::from(!fits[place]) {
                    continue;
                }
                counts[place].0 += 1;
                for (option, count) in facet.options.iter().zip(&mut counts[place].1) {
                    if tagged(row, facet, &option.value) {
                        *count += 1;
                    }
                }
            }
        }
        let asked = state.sort.as_ref().and_then(|(name, down)| self.columns.iter().position(|(at, sorts, _)| *sorts && at == name).map(|at| (at, *down)));
        let sort = asked.or(self.order);
        if let Some((column, down)) = sort {
            let key = |at: usize, column: usize| self.rows[at].sort.get(column).unwrap_or(&Sort::None);
            // Rows with the same key are in the default order, and then in the plugin's.
            let then = self.order.filter(|(by, _)| *by != column);
            rows.sort_by(|a, b| compare(key(*a, column), key(*b, column), down).then_with(|| then.map_or(Ordering::Equal, |(by, down)| compare(key(*a, by), key(*b, by), down))));
        }
        Sifted { rows, sort, counts, state: state.clone() }
    }

    /// The link that sorts by a column, by its place, or None if it cannot be sorted by. If it
    /// is sorted by now, the link sorts it the other way. If not, the link sorts it the way the
    /// default order does if that is by it, and otherwise down for numbers and up for text.
    pub fn sort_href(&self, hash: &str, column: usize, sifted: &Sifted) -> Option<String> {
        let (name, _, number) = self.columns.get(column).filter(|(_, sorts, _)| *sorts)?;
        let down = match (sifted.sort, self.order) {
            (Some((at, down)), _) if at == column => !down,
            (_, Some((at, down))) if at == column => down,
            _ => *number,
        };
        let value = if self.order == Some((column, down)) {
            String::new()
        } else if down {
            format!("-{name}")
        } else {
            name.clone()
        };
        Some(route::with_params(hash, &[(&param(&self.key, "sort"), value)]))
    }

    /// The link that chooses these values of a facet. It says nothing of the facet if they
    /// are its default, and `*` if they are none. A facet with `many` and a default says what
    /// is added to the default and taken from it.
    fn facet_href(&self, hash: &str, facet: &Facet, values: &[String]) -> String {
        let default = defaults(facet);
        let value = if values.len() == default.len() && values.iter().all(|value| default.contains(value)) {
            String::new()
        } else if values.is_empty() {
            ALL.to_string()
        } else if facet.many && !default.is_empty() {
            let added = values.iter().filter(|value| !default.contains(value)).map(|value| format!("+{value}"));
            let taken = default.iter().filter(|value| !values.contains(value)).map(|value| format!("-{value}"));
            added.chain(taken).collect::<Vec<_>>().join(",")
        } else {
            values.join(",")
        };
        route::with_params(hash, &[(&param(&self.key, &facet.name), value)])
    }

    /// The tabs of each facet, with its label. A tab is `current` if what it chooses is chosen.
    /// When none of a facet with `many`, more than one option and no `any` is chosen, all its
    /// rows are shown, so all its options are `current`.
    ///
    /// Choosing an option chooses it alone, or with `many` adds it to those chosen. Choosing an
    /// option that is chosen takes it out: with `many` from those chosen, and otherwise back to
    /// the default, or to all if it is the default.
    pub fn tabs(&self, hash: &str, sifted: &Sifted) -> Vec<(String, Vec<Tab>)> {
        self.facets
            .iter()
            .enumerate()
            .map(|(place, facet)| {
                let chosen = sifted.state.facets.iter().find(|(name, _)| *name == facet.name).map(|(_, values)| values.clone()).unwrap_or_default();
                let default = defaults(facet);
                let all = facet.many && facet.any.is_none() && facet.options.len() > 1 && chosen.is_empty();
                let (every, counts) = sifted.counts.get(place).cloned().unwrap_or_default();
                let mut tabs = Vec::new();
                if let Some(text) = &facet.any {
                    tabs.push(Tab { text: text.clone(), href: self.facet_href(hash, facet, &[]), current: chosen.is_empty(), count: Some(every.to_string()), ..Tab::default() });
                }
                let values = facet.options.iter().map(|option| &option.value);
                for (option, count) in facet.options.iter().zip(counts.iter().chain(std::iter::repeat(&0))) {
                    let on = chosen.contains(&option.value);
                    let choose: Vec<String> = match (facet.many, on) {
                        (true, _) if all => values.clone().filter(|value| **value != option.value).cloned().collect(),
                        (true, true) => chosen.iter().filter(|value| **value != option.value).cloned().collect(),
                        (true, false) => values.clone().filter(|value| **value == option.value || chosen.contains(value)).cloned().collect(),
                        (false, true) if chosen == default => Vec::new(),
                        (false, true) => default.clone(),
                        (false, false) => vec![option.value.clone()],
                    };
                    tabs.push(Tab {
                        text: option.text.clone(),
                        href: self.facet_href(hash, facet, &choose),
                        current: on || all,
                        state: option.state,
                        count: Some(count.to_string()),
                        title: option.title.clone(),
                        ..Tab::default()
                    });
                }
                (facet.label.clone(), tabs)
            })
            .collect()
    }

    /// The fragment with what was searched for set to `q`.
    pub fn search_href(&self, hash: &str, q: &str) -> String {
        search_href(hash, &self.key, q)
    }

    /// The link that takes out what the table chose of its facets and searched for, which goes
    /// back to their defaults. How it is sorted stays. None if they are at their defaults.
    pub fn clear_href(&self, hash: &str) -> Option<String> {
        let names: Vec<String> = self.facets.iter().map(|facet| param(&self.key, &facet.name)).chain([param(&self.key, "q")]).collect();
        let pairs: Vec<(&str, String)> = names.iter().map(|name| (name.as_str(), String::new())).collect();
        let clear = route::with_params(hash, &pairs);
        let (now, then) = (self.state(hash), self.state(&clear));
        (now.facets != then.facets || now.q != then.q).then_some(clear)
    }
}

/// What was typed in the search boxes of the tables under a key and is not in the URL yet. It
/// is put there once the reader stops typing, before a link is followed, and before the table
/// is drawn again. It is not put there once another fragment is gone to: it was of the history
/// entry left, which can no longer be written to. A fragment that is only replaced, as when a
/// filter of the page changes, is not another, so it is put there then.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Typing {
    typings: u64,
    pending: Option<u64>,
}

impl Typing {
    /// Notes that a box was typed in, and gives the number of this typing, for `take`.
    pub fn typed(&mut self) -> u64 {
        self.typings += 1;
        self.pending = Some(self.typings);
        self.typings
    }

    /// Whether what was typed is to be put in the URL now, and takes it if so. With a typing's
    /// number, only if it is the last: the reader typed again since.
    pub fn take(&mut self, typing: Option<u64>) -> bool {
        let due = self.pending.is_some() && typing.is_none_or(|typing| self.pending == Some(typing));
        if due {
            self.pending = None;
        }
        due
    }

    /// Notes that another fragment was gone to, which drops what is pending.
    pub fn navigated(&mut self) {
        self.pending = None;
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }
}

/// How a row is marked, by its place in the table's rows, wherever it is shown.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marks {
    pub current: bool,
    pub picked: bool,
    pub faded: bool,
    pub pick: Option<Action>,
    /// What it is known by, for its flash.
    pub key: Option<String>,
}

/// How the row at a place of a table is marked.
pub fn marks(table: &Table, at: usize) -> Marks {
    Marks {
        current: table.current == Some(at),
        picked: table.picked == Some(at),
        faded: table.faded.contains(&at),
        pick: table.picks.get(at).cloned().flatten(),
        key: table.keys.get(at).map(|(key, _)| key.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::{About, Cell, Head, Opt, State};

    fn opt(value: &str) -> Opt {
        Opt { value: value.into(), text: value.to_uppercase(), ..Opt::default() }
    }

    /// Fruit: a name, a price, where it grows and its colours.
    fn fruit() -> Table {
        let rows = [
            ("pear", Some(3.0), "spain", "green", "Pear from Spain"),
            ("apple", Some(2.0), "france", "red", "Apple from France"),
            ("fig", None, "spain", "purple", "Fig from Spain"),
            ("kiwi", Some(2.0), "chile", "green", "Kiwi from Chile"),
            ("lime", Some(1.0), "chile", "green", "Lime from Chile"),
        ];
        Table {
            head: vec![Head { text: "Name".into(), name: "name".into(), sort: true, ..Head::default() }, Head { text: "Price".into(), name: "price".into(), sort: true, number: true, ..Head::default() }, Head::text("Note")],
            rows: rows.iter().map(|_| vec![Cell::Name(String::new())]).collect(),
            sift: Some("fruit/list".into()),
            about: rows.iter().map(|(name, price, from, colour, text)| About::new().sort(*name).sort(*price).sort("x").tag("from", *from).tag("colour", *colour).text(*text)).collect(),
            facets: vec![
                Facet { name: "from".into(), label: "Grown in".into(), options: vec![opt("spain"), opt("france"), opt("chile")], any: Some("All".into()), many: true, ..Facet::default() },
                Facet { name: "colour".into(), options: vec![opt("green"), opt("red"), opt("purple")], any: Some("Any".into()), ..Facet::default() },
            ],
            search: Some("Search fruit".into()),
            ..Table::default()
        }
    }

    fn sifted(table: &Table, hash: &str) -> Sifted {
        let sieve = Sieve::new(table).unwrap();
        sieve.sift(&sieve.state(hash))
    }

    #[test]
    fn a_table_without_sift_has_no_sieve() {
        assert!(Sieve::new(&Table::default()).is_none());
        let table: Table = serde_json::from_str(r#"{"rows": [[{"Name": "a"}]], "head": [{"text": "A"}]}"#).unwrap();
        assert_eq!((table.sift, table.about, table.facets, table.search, table.order, table.head[0].sort), (None, vec![], vec![], None, None, false));
    }

    #[test]
    fn a_table_with_sift_survives_being_serialized() {
        let mut table = fruit();
        table.order = Some("-price".into());
        table.facets[0].default = Some("chile".into());
        table.facets[0].options[0].state = Some(State::Warn);
        table.facets[0].options[0].title = Some("Spain".into());
        let json = serde_json::to_string(&table).unwrap();
        assert_eq!(serde_json::from_str::<Table>(&json).unwrap(), table);
        let about: About = serde_json::from_str(r#"{"sort": ["None", {"Number": 1.5}, {"Text": "a"}]}"#).unwrap();
        assert_eq!(about, About::new().sort(None::<f64>).sort(1.5).sort("a"));
    }

    #[test]
    fn rows_sort_up_and_down_with_none_last_and_ties_in_their_order() {
        let table = fruit();
        assert_eq!(sifted(&table, "#/fruit").rows, [0, 1, 2, 3, 4]);
        assert_eq!(sifted(&table, "#/fruit?fruit%2Flist.sort=name").rows, [1, 2, 3, 4, 0]);
        // Apple and kiwi cost the same, and stay in their order either way. The fig has no price.
        let up = sifted(&table, "#/fruit?fruit/list.sort=price");
        assert_eq!((up.rows, up.sort), (vec![4, 1, 3, 0, 2], Some((1, false))));
        let down = sifted(&table, "#/fruit?fruit/list.sort=-price");
        assert_eq!((down.rows, down.sort), (vec![0, 1, 3, 4, 2], Some((1, true))));
        // A column that cannot be sorted by, or that there is not, is not taken.
        assert_eq!(sifted(&table, "#/fruit?fruit/list.sort=note").sort, None);
        assert_eq!(sifted(&table, "#/fruit?fruit/list.sort=-weight").rows, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn keys_compare_numbers_before_text_and_none_last() {
        let keys: Vec<Sort> = [Key::None, Key::from("b"), Key::from(2u8), Key::from("a"), Key::from(Some(-1i64)), Key::from(None::<f64>), Key::from(0.5)].into_iter().map(Sort::from).collect();
        let mut at: Vec<usize> = (0..keys.len()).collect();
        at.sort_by(|a, b| compare(&keys[*a], &keys[*b], false));
        assert_eq!(at, [4, 6, 2, 3, 1, 0, 5]);
        at.sort_by(|a, b| compare(&keys[*a], &keys[*b], true));
        assert_eq!(at, [1, 3, 2, 6, 4, 0, 5]);
    }

    #[test]
    fn text_sorts_without_its_case_and_then_as_it_is() {
        let keys: Vec<Sort> = ["banana", "Cherry", "apple", "Banana", "cherry", "Apple"].into_iter().map(|text| Sort::from(Key::from(text))).collect();
        let mut at: Vec<usize> = (0..keys.len()).collect();
        at.sort_by(|a, b| compare(&keys[*a], &keys[*b], false));
        assert_eq!(at, [5, 2, 3, 0, 1, 4]);
        at.sort_by(|a, b| compare(&keys[*a], &keys[*b], true));
        assert_eq!(at, [4, 1, 0, 3, 2, 5]);
    }

    #[test]
    fn a_number_that_is_not_finite_sorts_as_none() {
        assert_eq!([Key::from(f64::NAN), Key::from(f64::INFINITY), Key::from(f32::NEG_INFINITY), Key::from(Some(f64::NAN))], [Key::None, Key::None, Key::None, Key::None]);
        // One made without `From` is last, as none is, and its row stays where it is.
        let mut table = fruit();
        table.about[0].sort[1] = Key::Number(f64::NAN);
        assert_eq!(sifted(&table, "#/f?fruit/list.sort=price").rows, [4, 1, 3, 0, 2]);
        assert_eq!(sifted(&table, "#/f?fruit/list.sort=-price").rows, [1, 3, 4, 0, 2]);
        // It crosses as JSON as none, and the rest of the view with it.
        let json = serde_json::to_string(&table).unwrap();
        assert_eq!(serde_json::from_str::<Table>(&json).unwrap().about[0].sort[1], Key::None);
        let about: About = serde_json::from_str(r#"{"sort": [{"Number": null}, {"Number": 2}]}"#).unwrap();
        assert_eq!(about.sort, [Key::None, Key::Number(2.0)]);
    }

    #[test]
    fn the_default_order_is_used_until_the_query_names_another() {
        let table = Table { order: Some("-name".into()), ..fruit() };
        let sieve = Sieve::new(&table).unwrap();
        let now = sieve.sift(&sieve.state("#/fruit"));
        assert_eq!((now.rows.clone(), now.sort), (vec![0, 4, 3, 2, 1], Some((0, true))));
        // Sorting by the name sorts it up, which the query must say. Down again is the default,
        // which it need not.
        let up = sieve.sort_href("#/fruit?a=b", 0, &now).unwrap();
        assert_eq!(up, "#/fruit?a=b&fruit/list.sort=name");
        assert_eq!(sieve.sort_href(&up, 0, &sieve.sift(&sieve.state(&up))).unwrap(), "#/fruit?a=b");
        // A column of numbers is sorted down first.
        assert_eq!(sieve.sort_href("#/fruit", 1, &now).unwrap(), "#/fruit?fruit/list.sort=-price");
        assert_eq!(sieve.sort_href("#/fruit", 2, &now), None);
    }

    #[test]
    fn facets_and_across_and_or_within_many() {
        let table = fruit();
        assert_eq!(sifted(&table, "#/f?fruit/list.from=spain").rows, [0, 2]);
        assert_eq!(sifted(&table, "#/f?fruit/list.from=spain,chile").rows, [0, 2, 3, 4]);
        assert_eq!(sifted(&table, "#/f?fruit/list.from=spain,chile&fruit/list.colour=green").rows, [0, 3, 4]);
        // Colour is not `many`, so only its first option is taken.
        assert_eq!(sifted(&table, "#/f?fruit/list.colour=red,green").state.facets[1].1, ["green"]);
        // What the facets do not have is not taken.
        assert_eq!(sifted(&table, "#/f?fruit/list.from=mars,chile&fruit/list.size=big").rows, [3, 4]);
        assert_eq!(sifted(&table, "#/f?fruit/list.from=mars").rows, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn counts_are_with_the_other_facets_and_the_search() {
        let table = fruit();
        let now = sifted(&table, "#/f?fruit/list.from=chile&fruit/list.colour=green&fruit/list.q=I");
        // From: green fruit with an "i": pear (spain), kiwi and lime (chile). Fig is purple.
        assert_eq!(now.counts[0], (3, vec![1, 0, 2]));
        // Colour: fruit from Chile with an "i": kiwi and lime.
        assert_eq!(now.counts[1], (2, vec![2, 0, 0]));
        assert_eq!(now.rows, [3, 4]);
        let tabs = Sieve::new(&table).unwrap().tabs("#/f", &now);
        assert_eq!(tabs[0].0, "Grown in");
        let counts: Vec<_> = tabs[0].1.iter().map(|tab| (tab.text.as_str(), tab.count.clone().unwrap(), tab.current)).collect();
        assert_eq!(counts, [("All", "3".into(), false), ("SPAIN", "1".into(), false), ("FRANCE", "0".into(), false), ("CHILE", "2".into(), true)]);
    }

    #[test]
    fn a_search_finds_rows_by_their_text_in_any_case() {
        let table = fruit();
        assert_eq!(sifted(&table, "#/f?fruit/list.q=FROM+spain").rows, [0, 2]);
        assert_eq!(sifted(&table, "#/f?fruit/list.q=nothing").rows, Vec::<usize>::new());
        let sieve = Sieve::new(&table).unwrap();
        assert_eq!(sieve.search_href("#/f?x=1", "from Spain"), "#/f?x=1&fruit/list.q=from+Spain");
        assert_eq!(sieve.search_href("#/f?fruit/list.q=a&x=1", ""), "#/f?x=1");
    }

    #[test]
    fn tabs_link_to_their_choice_keeping_the_rest_of_the_query() {
        let table = fruit();
        let sieve = Sieve::new(&table).unwrap();
        let hash = "#/f?view=all&fruit/list.from=spain&other/list.from=chile";
        let tabs = sieve.tabs(hash, &sieve.sift(&sieve.state(hash)));
        let hrefs: Vec<&str> = tabs[0].1.iter().map(|tab| tab.href.as_str()).collect();
        // With `many`, an option is added to what is chosen, or taken out of it.
        assert_eq!(hrefs, ["#/f?view=all&other/list.from=chile", "#/f?view=all&other/list.from=chile", "#/f?view=all&fruit/list.from=spain,france&other/list.from=chile", "#/f?view=all&fruit/list.from=spain,chile&other/list.from=chile"]);
        // Without, an option is chosen alone.
        let hrefs: Vec<&str> = tabs[1].1.iter().map(|tab| tab.href.as_str()).collect();
        assert_eq!(hrefs[3], "#/f?view=all&fruit/list.from=spain&other/list.from=chile&fruit/list.colour=purple");
        // The links are read back as they were meant.
        assert_eq!(sieve.state(hrefs[3]).facets, [("from".into(), vec!["spain".into()]), ("colour".into(), vec!["purple".into()])]);
    }

    #[test]
    fn a_facet_of_one_option_without_all_is_a_toggle() {
        let table = Table { facets: vec![Facet { name: "ripe".into(), options: vec![Opt { value: "yes".into(), text: "Ripe".into(), state: Some(State::Good), ..Opt::default() }], ..Facet::default() }], ..fruit() };
        let table = Table { about: table.about.iter().enumerate().map(|(at, about)| if at % 2 == 0 { about.clone().tag("ripe", "yes") } else { about.clone() }).collect(), ..table };
        let sieve = Sieve::new(&table).unwrap();
        let off = sieve.sift(&sieve.state("#/f"));
        let tab = &sieve.tabs("#/f", &off)[0].1;
        assert_eq!((tab.len(), tab[0].current, tab[0].count.as_deref(), tab[0].state, tab[0].href.as_str()), (1, false, Some("3"), Some(State::Good), "#/f?fruit/list.ripe=yes"));
        assert_eq!(off.rows.len(), 5);
        let on = sieve.sift(&sieve.state(&tab[0].href));
        assert_eq!(on.rows, [0, 2, 4]);
        let tab = &sieve.tabs(&tab[0].href, &on)[0].1;
        assert_eq!((tab[0].current, tab[0].href.as_str()), (true, "#/f"));
    }

    #[test]
    fn a_default_is_chosen_until_the_query_says_otherwise() {
        let mut table = fruit();
        table.facets[0].default = Some("spain,chile".into());
        table.facets[1].default = Some("green".into());
        let sieve = Sieve::new(&table).unwrap();
        let now = sieve.sift(&sieve.state("#/f"));
        assert_eq!(now.state.facets, [("from".into(), vec!["spain".into(), "chile".into()]), ("colour".into(), vec!["green".into()])]);
        assert_eq!(now.rows, [0, 3, 4]);
        assert_eq!(state("#/f", "fruit/list", &table.facets), now.state);
        // All is `*`, which is not the default.
        let tabs = sieve.tabs("#/f", &now);
        assert_eq!((tabs[0].1[0].href.as_str(), tabs[0].1[0].current), ("#/f?fruit/list.from=*", false));
        let all = sieve.sift(&sieve.state("#/f?fruit/list.from=*"));
        assert_eq!(all.rows, [0, 3, 4]);
        assert_eq!(all.state.facets[0].1, Vec::<String>::new());
        assert!(sieve.tabs("#/f?fruit/list.from=*", &all)[0].1[0].current);
        // Choosing the default again says nothing of it.
        assert_eq!(sieve.tabs("#/f?fruit/list.from=chile", &sieve.sift(&sieve.state("#/f?fruit/list.from=chile")))[0].1[1].href, "#/f");
        // A facet with no default needs no `*` for all.
        assert_eq!(Sieve::new(&fruit()).unwrap().tabs("#/f?fruit/list.from=chile", &all)[0].1[0].href, "#/f");
    }

    #[test]
    fn clearing_goes_back_to_the_defaults() {
        let mut table = fruit();
        table.facets[1].default = Some("green".into());
        let sieve = Sieve::new(&table).unwrap();
        assert_eq!(sieve.clear_href("#/f?x=1"), None);
        assert_eq!(sieve.clear_href("#/f?x=1&fruit/list.colour=green"), None);
        assert_eq!(sieve.clear_href("#/f?fruit/list.colour=red&x=1&fruit/list.q=zzz&fruit/list.sort=name&other.q=a").as_deref(), Some("#/f?x=1&fruit/list.sort=name&other.q=a"));
        assert_eq!(sieve.clear_href("#/f?fruit/list.colour=*").as_deref(), Some("#/f"));
    }

    #[test]
    fn rows_keep_their_marks_by_their_place_once_sifted() {
        let pick = Action { name: "fruit/pick".into(), args: serde_json::Value::Null };
        let table = Table { current: Some(1), picked: Some(4), faded: vec![0], picks: vec![None, None, None, None, Some(pick.clone())], keys: (0..5).map(|at| (format!("k{at}"), 0)).collect(), ..fruit() };
        let now = sifted(&table, "#/f?fruit/list.sort=name");
        let marked: Vec<(usize, bool, bool, bool, Option<String>)> = now.rows.iter().map(|at| (*at, marks(&table, *at))).map(|(at, m)| (at, m.current, m.picked, m.faded, m.key)).collect();
        assert_eq!(marked, [(1, true, false, false, Some("k1".into())), (2, false, false, false, Some("k2".into())), (3, false, false, false, Some("k3".into())), (4, false, true, false, Some("k4".into())), (0, false, false, true, Some("k0".into()))]);
        assert_eq!(marks(&table, 4).pick, Some(pick));
        assert_eq!(marks(&table, 9), Marks::default());
    }

    #[test]
    fn choosing_what_is_chosen_takes_it_out() {
        // Colour has more than one option, no `many`, no `any` and no default.
        let mut table = fruit();
        table.facets[1].any = None;
        let sieve = Sieve::new(&table).unwrap();
        let hash = "#/f?fruit/list.colour=red";
        let tabs = &sieve.tabs(hash, &sieve.sift(&sieve.state(hash)))[1].1;
        assert_eq!(tabs.iter().map(|tab| (tab.current, tab.href.as_str())).collect::<Vec<_>>(), [(false, "#/f?fruit/list.colour=green"), (true, "#/f"), (false, "#/f?fruit/list.colour=purple")]);
        // With a default, the default is gone back to, and from the default, all.
        table.facets[1].default = Some("green".into());
        let sieve = Sieve::new(&table).unwrap();
        let tabs = &sieve.tabs(hash, &sieve.sift(&sieve.state(hash)))[1].1;
        assert_eq!(tabs[1].href, "#/f");
        let tabs = &sieve.tabs("#/f", &sieve.sift(&sieve.state("#/f")))[1].1;
        assert_eq!((tabs[0].current, tabs[0].href.as_str()), (true, "#/f?fruit/list.colour=*"));
        // With `many`, the option is taken out of those chosen, and the last of them gives all.
        let hash = "#/f?fruit/list.from=spain,chile";
        let tabs = &sieve.tabs(hash, &sieve.sift(&sieve.state(hash)))[0].1;
        assert_eq!((tabs[1].current, tabs[1].href.as_str()), (true, "#/f?fruit/list.from=chile"));
        let tabs = &sieve.tabs("#/f?fruit/list.from=chile", &sieve.sift(&sieve.state("#/f?fruit/list.from=chile")))[0].1;
        assert_eq!((tabs[3].current, tabs[3].href.as_str()), (true, "#/f"));
    }

    #[test]
    fn what_cannot_be_in_the_query_is_not_used() {
        let mut table = fruit();
        table.facets[0].options.extend([opt(""), opt("a,b"), opt("*"), opt("spain"), opt("peru")]);
        table.facets.push(Facet { name: "from".into(), options: vec![opt("x")], ..Facet::default() });
        for name in ["", "a.b", "sort", "q", "a\nb"] {
            table.facets.push(Facet { name: name.into(), options: vec![opt("x")], ..Facet::default() });
        }
        let sieve = Sieve::new(&table).unwrap();
        assert_eq!(sieve.facets().iter().map(|facet| facet.name.as_str()).collect::<Vec<_>>(), ["from", "colour"]);
        assert_eq!(sieve.facets()[0].options.iter().map(|option| option.value.as_str()).collect::<Vec<_>>(), ["spain", "france", "chile", "peru"]);
        assert_eq!(sieve.state("#/f?fruit/list.from=a,b").facets[0].1, Vec::<String>::new());
        assert_eq!(state("#/f?fruit/list.sort=name", "fruit/list", &table.facets).facets.len(), 2);
        // A key with a `.`, or none, is not a key: the table is drawn as one without `sift`.
        for key in ["fruit.list", "", "fruit/\u{7}"] {
            let key = key.to_string();
            assert!(Sieve::new(&Table { sift: Some(key.clone()), ..fruit() }).is_none(), "{key:?}");
            assert_eq!(state(&format!("#/f?{key}.q=a"), &key, &table.facets), Sift::default());
        }
        // A column needs a name that can be in the query to be sorted by.
        let mut table = fruit();
        table.head[0].name = "-name".into();
        table.head[1].name = "pri.ce".into();
        let sieve = Sieve::new(&table).unwrap();
        assert!(!sieve.sorts(0) && !sieve.sorts(1));
    }

    #[test]
    fn a_link_made_from_no_fragment_stays_on_the_site() {
        let sieve = Sieve::new(&fruit()).unwrap();
        let now = sieve.sift(&sieve.state(""));
        assert_eq!(sieve.sort_href("", 0, &now).unwrap(), "#/?fruit/list.sort=name");
        assert_eq!(sieve.tabs("", &now)[0].1[1].href, "#/?fruit/list.from=spain");
        assert_eq!(sieve.search_href("", "fig"), "#/?fruit/list.q=fig");
        assert_eq!(sieve.search_href("", ""), "");
        assert_eq!(sieve.clear_href("#?fruit/list.q=fig").as_deref(), Some("#/"));
    }

    #[test]
    fn a_search_is_without_spaces_at_its_ends() {
        let table = fruit();
        assert_eq!(sifted(&table, "#/f?fruit/list.q=++lime+").rows, [4]);
        assert_eq!(sifted(&table, "#/f?fruit/list.q=++lime+").state.q, "lime");
        assert_eq!(sifted(&table, "#/f?fruit/list.q=+++").rows.len(), 5);
        let sieve = Sieve::new(&table).unwrap();
        assert_eq!(sieve.search_href("#/f", " fig "), "#/f?fruit/list.q=fig");
        assert_eq!(sieve.search_href("#/f?fruit/list.q=fig", "  "), "#/f");
        // A search with spaces in it keeps them.
        assert_eq!(sifted(&table, "#/f?fruit/list.q=from+chile").rows, [3, 4]);
        assert_eq!(sifted(&table, "#/f?fruit/list.q=fromchile").rows, Vec::<usize>::new());
    }

    #[test]
    fn a_page_is_its_fragment_without_what_tables_keep() {
        assert_eq!(page("#/2026-12/main?workflow=a&fruit/list.sort=-name&fruit/list.q=b&job=c"), "#/2026-12/main?workflow=a&job=c");
        assert_eq!(page("#/2026-12/main?workflow=a"), "#/2026-12/main?workflow=a");
        assert_eq!(page("#/x?fruit/list.q=b"), "#/x");
        assert_ne!(page("#/x?list=a&fruit/list.q=b"), page("#/x?list=b&fruit/list.q=b"));
        // However it is written: encoded or not, and with no fragment or an empty one.
        assert_eq!(page("#/x?job=GCC+(test)&w=a%2Fb"), page("#/x?job=GCC%20%28test%29&fruit/list.q=b&w=a/b"));
        assert_eq!(page(""), page("#"));
        assert_eq!(page(""), page("#/?fruit/list.sort=name"));
        assert_eq!(page("#/x?job="), page("#/x"));
    }

    #[test]
    fn a_page_is_left_only_when_more_than_its_tables_change() {
        // The fragment as the core last knew it, which is as a filter of the page last put it
        // there (`route::with_params`), and as it is gone to.
        let filtered = route::with_params("#/2026-12/main", &[("workflow", "Lint".into())]);
        let sorted = Sieve::new(&fruit()).unwrap().sort_href(&filtered, 0, &Sifted::default()).unwrap();
        assert_eq!(page(&filtered), page(&sorted));
        // Going back to the page with no filter is going to another view of it.
        assert_ne!(page(&sorted), page("#/2026-12/main"));
        assert_ne!(page("#/2026-12/main?fruit/list.q=a"), page("#/2026-12/main?workflow=Lint&fruit/list.q=a"));
    }

    #[test]
    fn what_a_table_does_not_have_is_not_taken_from_the_query() {
        let hash = "#/f?fruit/list.q=lime&fruit/list.sort=-note&fruit/list.size=big";
        let without = Table { search: None, ..fruit() };
        let sieve = Sieve::new(&without).unwrap();
        let now = sieve.state(hash);
        assert_eq!((now.q.as_str(), now.sort.clone(), now.facets.len()), ("", None, 2));
        assert_eq!(sieve.sift(&now).rows.len(), 5);
        // So it is at its defaults, with nothing to clear.
        assert_eq!(sieve.clear_href(hash), None);
        let with = Sieve::new(&fruit()).unwrap();
        assert_eq!((with.state(hash).q.as_str(), with.state(hash).sort), ("lime", None));
        assert_eq!(with.state("#/f?fruit/list.sort=-price").sort, Some(("price".into(), true)));
    }

    #[test]
    fn a_column_is_first_sorted_the_way_its_default_is_then_down_for_numbers_and_up_for_text() {
        let table = Table { order: Some("-name".into()), ..fruit() };
        let sieve = Sieve::new(&table).unwrap();
        // Sorted by price: name is first sorted down, as its default order is.
        let by_price = sieve.sift(&sieve.state("#/f?fruit/list.sort=price"));
        assert_eq!(sieve.sort_href("#/f?fruit/list.sort=price", 0, &by_price).unwrap(), "#/f");
        let sieve = Sieve::new(&fruit()).unwrap();
        let now = sieve.sift(&sieve.state("#/f"));
        assert_eq!(sieve.sort_href("#/f", 0, &now).unwrap(), "#/f?fruit/list.sort=name");
        assert_eq!(sieve.sort_href("#/f", 1, &now).unwrap(), "#/f?fruit/list.sort=-price");
        // Sorted by a column, it is sorted the other way.
        let down = sieve.sift(&sieve.state("#/f?fruit/list.sort=-price"));
        assert_eq!(sieve.sort_href("#/f?fruit/list.sort=-price", 1, &down).unwrap(), "#/f?fruit/list.sort=price");
    }

    #[test]
    fn rows_with_the_same_key_are_in_the_default_order_then_the_plugins() {
        // Apple and kiwi cost the same: by the default order, name down, kiwi is first.
        let table = Table { order: Some("-name".into()), ..fruit() };
        assert_eq!(sifted(&table, "#/f?fruit/list.sort=price").rows, [4, 3, 1, 0, 2]);
        assert_eq!(sifted(&table, "#/f?fruit/list.sort=-price").rows, [0, 3, 1, 4, 2]);
        // Without one, they are in the plugin's order.
        assert_eq!(sifted(&fruit(), "#/f?fruit/list.sort=-price").rows, [0, 1, 3, 4, 2]);
    }

    #[test]
    fn a_search_finds_each_word_anywhere() {
        let table = fruit();
        assert_eq!(sifted(&table, "#/f?fruit/list.q=chile+from").rows, [3, 4]);
        assert_eq!(sifted(&table, "#/f?fruit/list.q=CHI++li").rows, [4]);
        assert_eq!(sifted(&table, "#/f?fruit/list.q=chile+spain").rows, Vec::<usize>::new());
    }

    #[test]
    fn a_facet_with_many_and_a_default_is_written_as_what_changed() {
        let mut table = fruit();
        table.facets[0].default = Some("spain,chile".into());
        let sieve = Sieve::new(&table).unwrap();
        let tabs = |hash: &str| sieve.tabs(hash, &sieve.sift(&sieve.state(hash)))[0].1.clone();
        // Adding France, and taking Spain out.
        assert_eq!(tabs("#/f")[2].href, "#/f?fruit/list.from=%2Bfrance");
        assert_eq!(tabs("#/f")[1].href, "#/f?fruit/list.from=-spain");
        assert_eq!(tabs("#/f?fruit/list.from=%2Bfrance")[1].href, "#/f?fruit/list.from=%2Bfrance,-spain");
        assert_eq!(sieve.state("#/f?fruit/list.from=%2Bfrance,-spain").facets[0].1, ["france", "chile"]);
        // A `+` that was not encoded is read as a space, and is taken as a `+`.
        assert_eq!(sieve.state("#/f?fruit/list.from=+france").facets[0].1, ["spain", "france", "chile"]);
        // A plain list is still read as it is.
        assert_eq!(sieve.state("#/f?fruit/list.from=france").facets[0].1, ["france"]);
        // Taking out all of the default is all.
        assert_eq!(sieve.state("#/f?fruit/list.from=-spain,-chile").facets[0].1, Vec::<String>::new());
        // What the facet does not have is not taken.
        assert_eq!(sieve.state("#/f?fruit/list.from=%2Bmars,-mars").facets[0].1, ["spain", "chile"]);
        // Without a default, or without `many`, a list is written.
        assert_eq!(Sieve::new(&fruit()).unwrap().tabs("#/f?fruit/list.from=chile", &Sifted { state: sieve.state("#/f?fruit/list.from=chile"), ..Sifted::default() })[0].1[1].href, "#/f?fruit/list.from=spain,chile");
    }

    #[test]
    fn all_of_a_facet_with_many_and_no_all_tab_shows_each_option_chosen() {
        let mut table = fruit();
        table.facets[0].any = None;
        let sieve = Sieve::new(&table).unwrap();
        let tabs = |hash: &str| sieve.tabs(hash, &sieve.sift(&sieve.state(hash)))[0].1.clone();
        let all = tabs("#/f");
        assert!(all.iter().all(|tab| tab.current));
        // Taking one out of all leaves the others.
        assert_eq!(all[0].href, "#/f?fruit/list.from=france,chile");
        // Taking out the last chosen goes back to all, which needs no `*` without a default,
        // and is `*`, written as it is, with one.
        assert_eq!(tabs("#/f?fruit/list.from=chile")[2].href, "#/f");
        table.facets[0].default = Some("chile".into());
        let sieve = Sieve::new(&table).unwrap();
        let tabs = sieve.tabs("#/f", &sieve.sift(&sieve.state("#/f")))[0].1.clone();
        assert_eq!((tabs[0].current, tabs[2].current, tabs[2].href.as_str()), (false, true, "#/f?fruit/list.from=*"));
        assert!(sieve.tabs("#/f?fruit/list.from=*", &sieve.sift(&sieve.state("#/f?fruit/list.from=*")))[0].1.iter().all(|tab| tab.current));
    }

    #[test]
    fn option_values_that_would_be_read_as_changes_are_not_used() {
        let mut table = fruit();
        table.facets[0].options.extend([opt("+a"), opt("-b"), opt(" c"), opt("d")]);
        let sieve = Sieve::new(&table).unwrap();
        assert_eq!(sieve.facets()[0].options.iter().map(|option| option.value.as_str()).collect::<Vec<_>>(), ["spain", "france", "chile", "d"]);
    }

    #[test]
    fn clearing_is_offered_whenever_the_facets_or_search_are_not_their_defaults() {
        let sieve = Sieve::new(&fruit()).unwrap();
        assert_eq!(sieve.clear_href("#/f?fruit/list.sort=name"), None);
        assert_eq!(sieve.clear_href("#/f?fruit/list.from=spain&fruit/list.sort=name").as_deref(), Some("#/f?fruit/list.sort=name"));
        assert_eq!(sieve.clear_href("#/f?fruit/list.q=a").as_deref(), Some("#/f"));
    }

    #[test]
    fn what_is_typed_is_put_in_the_url_unless_another_fragment_is_gone_to() {
        let mut typing = Typing::default();
        let first = typing.typed();
        let last = typing.typed();
        // Only the last typing puts it there, once.
        assert!(!typing.take(Some(first)));
        assert!(typing.take(Some(last)) && !typing.take(Some(last)) && !typing.take(None));
        // A filter of the page replacing the fragment is not going to another: it is put in
        // the fragment as it is now, with the filter.
        let typed = typing.typed();
        let replaced = route::with_params("#/2026-12/main", &[("workflow", "Lint".into())]);
        assert!(typing.take(Some(typed)));
        assert_eq!(search_href(&replaced, "fruit/list", "fig "), "#/2026-12/main?workflow=Lint&fruit/list.q=fig");
        // Going back drops it, whether it is due or taken before a link is followed.
        let typed = typing.typed();
        typing.navigated();
        assert!(!typing.pending() && !typing.take(Some(typed)) && !typing.take(None));
    }

    #[test]
    fn a_plugin_is_not_given_what_tables_keep_in_the_query() {
        let query = route::query("#/fruit?view=all&fruit/list.from=spain&fruit/list.q=fig&month=2026-12");
        assert_eq!(own_query(query), [("view".to_string(), "all".to_string()), ("month".to_string(), "2026-12".to_string())]);
    }

    #[test]
    fn tables_with_the_same_key_share_what_was_chosen() {
        let one = fruit();
        let two = Table { facets: vec![one.facets[0].clone()], ..fruit() };
        let hash = "#/f?fruit/list.from=chile&fruit/list.q=lime";
        assert_eq!(sifted(&one, hash).rows, sifted(&two, hash).rows);
        assert_eq!(sifted(&two, hash).rows, [4]);
    }
}
