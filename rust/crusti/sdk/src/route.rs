//! Where the site is, as the fragment of its URL, as it is served as files from a bucket and
//! nothing can route paths to it.
//!
//! - `#/` and `#/2026` are a year.
//! - `#/2026/main` is a branch over a year.
//! - `#/test/test/integration:some_test` is a test target, `//test/integration:some_test`, and
//!   `#/test/@repo//pkg:some_test` one of another repository, `@repo//pkg:some_test`.
//! - `#/runs/2026-11/main` and `#/runs/2026-11-05/main` are the commits of a branch, with their
//!   runs, over a month or on a day.
//! - `#/2026-11/main` is a branch in a month, and `#/2026-11-05/release/v1.40` a branch on a day.
//! - `#/week/2026-11-05/main` and `#/30-days/2026-11-05/main` are a branch over the 7 or 30
//!   days to a day, it included, with the commits and their runs.
//! - `#/search?q=abc1234` is the commits found by the start of their sha, or words of their title.
//! - `#/oncall` is who is on-call, and what they have to do, `#/oncall?view=calendar` the
//!   rotation as a calendar of this month, `#/oncall?month=2027-01` of another, and
//!   `#/oncall?view=shifts` as a list of shifts.
//! - `#/2026-11` and `#/2026-11-05` are all the branches in a month or on a day, which is a
//!   branch whose name is empty.
//! - `this-month` and `this-year`, in place of the month or year a route starts with (after
//!   `runs/`, of a month), are the one it is today, so that `#/runs/this-month/main`,
//!   `#/this-month/main` and `#/this-year/main` can be linked to from where the date cannot be
//!   written, and stay of the time they are looked at. `#/this-week/main` and
//!   `#/last-30-days/main` are likewise the 7 and 30 days to today, which are what the "last
//!   week" and "last month" badges of a branch are of.
//!
//! Those are CI's own, but for `#/test/...` and `#/oncall`, which are each of a section of the
//! site which claims what is under a name, as `Claim`, and says itself what is there. What is
//! after the name of a section is percent-encoded in a link to it, as a branch is, but that `:`
//! and `@` are as they are, and is decoded where the site is read.

// The names which CI's own pages are under, beside those which start with a digit, as years and
// dates do, and those of each `Window`. None of them can be claimed.

/// What the commits which are searched for are under.
const SEARCH: &str = "search";
/// What the commits of a branch, with their runs, are under.
const RUNS: &str = "runs";
/// In place of a month, the one it is today.
const THIS_MONTH: &str = "this-month";
/// In place of a year, the one it is today.
const THIS_YEAR: &str = "this-year";

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// A year, or this one.
    Year(Option<i32>),
    /// A branch over a year.
    Branch { year: i32, branch: String },
    /// What is under a name which a section of the site claims, and what is after it there,
    /// which is the section's to read.
    Section { name: String, rest: String },
    /// The commits which match what is searched for.
    Search { query: String },
    /// A branch, over a month or on one of its days.
    Month { month: String, day: Option<String>, branch: String, runs: bool },
    /// A branch over some days to a day (`YYYY-MM-DD`), it included.
    Days { window: Window, end: String, branch: String },
}

/// How many days to a day a page of a branch is over, as its badges are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Window {
    Week,
    Days30,
}

impl Window {
    const ALL: [Window; 2] = [Window::Week, Window::Days30];

    pub fn days(self) -> i64 {
        match self {
            Window::Week => 7,
            Window::Days30 => 30,
        }
    }

    /// What it is in a route, to a day, and to today.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Window::Week => ("week", "this-week"),
            Window::Days30 => ("30-days", "last-30-days"),
        }
    }

    /// The link to a branch over it to today, which stays of today as the date changes.
    pub fn today_href(self, branch: &str) -> String {
        format!("#/{}/{}", self.names().1, encode(branch, false))
    }

    /// What it is to a day, as it is shown: `7 days to Tue 1 Dec`.
    pub fn to(self, end: &str) -> String {
        format!("{} days to {}", self.days(), crate::model::short_day(end))
    }
}

use crate::model::{is_day, is_month};

fn is_date(text: &str, len: usize) -> bool {
    if len == 7 { is_month(text) } else { is_day(text) }
}

/// Whether a section can claim a name: it is a name, and not one that CI's own pages are
/// under, as the parser has them.
pub fn claimable(name: &str) -> bool {
    let taken = [SEARCH, RUNS, THIS_MONTH, THIS_YEAR].contains(&name) || Window::ALL.iter().any(|window| name == window.names().0 || name == window.names().1);
    let named = name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    named && name.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && !taken
}

/// What a section of the site claims of where the site is: all that is under a name, as
/// `#/<name>`, or `#/<name>/...`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Claim {
    pub name: &'static str,
    /// Whether there is something after the name, which there then has to be, or nothing, which
    /// there then cannot be.
    pub rest: bool,
}

impl Claim {
    /// Whether it can be claimed: a name, which is not one that CI's own pages are under, as
    /// the parser has them. One which cannot be is not taken as claimed.
    pub fn allowed(&self) -> bool {
        claimable(self.name)
    }

    /// The link to what is under it, at what is after its name, if it has that there: none to
    /// nothing after it, if there has to be something, nor to something, if there cannot be.
    pub fn href(&self, rest: &str) -> Option<String> {
        let rest = rest.trim_matches('/');
        (self.rest != rest.is_empty()).then(|| Route::Section { name: self.name.into(), rest: rest.into() }.href())
    }
}

impl Route {
    /// Where a fragment is, `today` (`YYYY-MM-DD`) being what `this-week`, `last-30-days`,
    /// `this-month` and `this-year` are of, if no section claims any of it.
    pub fn parse(hash: &str, today: &str) -> Route {
        Route::parse_among(hash, today, &[])
    }

    /// As `parse`, with what sections of the site claim.
    pub fn parse_among(hash: &str, today: &str, claims: &[Claim]) -> Route {
        let path = hash.trim_start_matches('#');
        let path = path.split_once('?').map_or(path, |(path, _)| path).trim_matches('/');
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        let first = match first {
            THIS_MONTH => today.get(..7).unwrap_or(first),
            THIS_YEAR => today.get(..4).unwrap_or(first),
            _ => first,
        };
        if first == SEARCH && rest.is_empty() {
            let query = query(hash).into_iter().find(|(name, _)| name == "q").map(|(_, v)| v).unwrap_or_default();
            return Route::Search { query };
        }
        if let Some(claim) = claims.iter().find(|claim| claim.name == first && claim.allowed()) {
            // What it does not have is nowhere, as what is not found is.
            if claim.rest == rest.is_empty() {
                return Route::Year(None);
            }
            return Route::Section { name: first.into(), rest: decode(rest, false) };
        }
        if rest.is_empty() {
            if is_date(first, 7) || is_date(first, 10) {
                return Route::Month {
                    month: first[..7].into(),
                    day: (first.len() == 10).then(|| first.into()),
                    branch: String::new(),
                    runs: false,
                };
            }
            let year = first.len() == 4 && first.bytes().all(|b| b.is_ascii_digit());
            return Route::Year(first.parse().ok().filter(|_| year));
        }
        for window in Window::ALL {
            let (dated, of_today) = window.names();
            let (end, branch) = if first == dated {
                rest.split_once('/').unwrap_or((rest, ""))
            } else if first == of_today {
                (today.get(..10).unwrap_or_default(), rest)
            } else {
                continue;
            };
            if !is_day(end) || branch.is_empty() {
                return Route::Year(None);
            }
            return Route::Days { window, end: end.into(), branch: decode(branch, false) };
        }
        if first == RUNS {
            return match Route::parse(rest, today) {
                Route::Month { month, day, branch, .. } => Route::Month { month, day, branch, runs: true },
                _ => Route::Year(None),
            };
        }
        let branch = decode(rest, false);
        if first.len() == 4 && first.chars().all(|c| c.is_ascii_digit()) {
            Route::Branch { year: first.parse().unwrap_or_default(), branch }
        } else if is_date(first, 7) {
            Route::Month { month: first.into(), day: None, branch, runs: false }
        } else if is_date(first, 10) {
            Route::Month { month: first[..7].into(), day: Some(first.into()), branch, runs: false }
        } else {
            Route::Year(None)
        }
    }

    /// Where it is on a site whose first page is the section `home`, which has none of CI's
    /// pages: all that is not in a section is that first page. Until something claims `home`,
    /// or if what does always has something after its name, it stays as it is.
    pub fn homed(self, home: Option<&str>, claims: &[Claim]) -> Route {
        let first = home.filter(|home| claims.iter().any(|claim| claim.name == *home && !claim.rest && claim.allowed()));
        match (first, self) {
            (_, section @ Route::Section { .. }) | (None, section) => section,
            (Some(home), _) => Route::Section { name: home.into(), rest: String::new() },
        }
    }

    pub fn href(&self) -> String {
        match self {
            Route::Year(None) => "#/".into(),
            Route::Year(Some(year)) => format!("#/{year}"),
            Route::Branch { year, branch } => format!("#/{year}/{}", encode(branch, false)),
            Route::Section { name, rest } if rest.is_empty() => format!("#/{name}"),
            // As a path, but that `:` and `@` are as they are, which a fragment can have, and
            // which the names of test targets do. Only they are encoded as these are.
            Route::Section { name, rest } => format!("#/{name}/{}", encode(rest, false).replace("%3A", ":").replace("%40", "@")),
            Route::Search { query } => with_query(&format!("#/{SEARCH}"), &[("q", query.clone())]),
            Route::Days { window, end, branch } => format!("#/{}/{end}/{}", window.names().0, encode(branch, false)),
            Route::Month { month, day, branch, runs } => format!(
                "#/{}{}{}{}",
                if *runs { format!("{RUNS}/") } else { String::new() },
                day.as_ref().unwrap_or(month),
                if branch.is_empty() { "" } else { "/" },
                encode(branch, false)
            ),
        }
    }
}

/// What is after the `?` of the fragment, as names and values, which say how a page is filtered
/// and are not where it is.
pub fn query(hash: &str) -> Vec<(String, String)> {
    let Some((_, query)) = hash.split_once('?') else {
        return Vec::new();
    };
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (decode(name, true), decode(value, true)))
        .filter(|(_, value)| !value.is_empty())
        .collect()
}

/// The fragment of a page, with how it is filtered, if it is.
pub fn with_query(hash: &str, pairs: &[(&str, String)]) -> String {
    let path = hash.split_once('?').map_or(hash, |(path, _)| path);
    let query: Vec<String> = pairs
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(name, value)| format!("{}={}", encode(name, true), encode(value, true)))
        .collect();
    if query.is_empty() { path.to_string() } else { format!("{path}?{}", query.join("&")) }
}

/// The fragment of a page with the names given set to their values, or taken out where a value
/// is empty. The rest of the query stays as it is, in its order, so what others keep in it
/// stays too. An empty fragment is the first page, `#/`. If nothing changes, the fragment is
/// given back as it is.
pub fn with_params(hash: &str, pairs: &[(&str, String)]) -> String {
    let was = query(hash);
    let mut now = was.clone();
    for (name, value) in pairs {
        let at = now.iter().position(|(at, _)| at == name);
        now.retain(|(at, _)| at != name);
        if !value.is_empty() {
            now.insert(at.unwrap_or(now.len()), (name.to_string(), value.clone()));
        }
    }
    if now == was {
        return hash.to_string();
    }
    let path = hash.split_once('?').map_or(hash, |(path, _)| path);
    let path = if path.is_empty() || path == "#" { "#/" } else { path };
    let now: Vec<(&str, String)> = now.iter().map(|(name, value)| (name.as_str(), value.clone())).collect();
    with_query(path, &now)
}

/// Encodes a value of the query, in which a space is `+`, or a path, a branch's, in which `+`
/// is itself. In the query, `*` and `,` are left as they are: neither is read as anything but
/// itself there, and a table's choices are written with them (`sift`).
pub fn encode(text: &str, query: bool) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b'(' | b')' => {
                (b as char).to_string()
            }
            b'*' | b',' if query => (b as char).to_string(),
            b' ' if query => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn decode(text: &str, query: bool) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' if query => out.push(b' '),
            // Only what is two hex digits, and not what would otherwise be read as a number,
            // as `+f` would.
            b'%' if i + 3 <= bytes.len() && bytes[i + 1..i + 3].iter().all(u8::is_ascii_hexdigit) => {
                match u8::from_str_radix(text.get(i + 1..i + 3).unwrap_or(""), 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The link to a branch over a month, or on a day.
pub fn month_href(month: &str, day: Option<&str>, branch: &str) -> String {
    Route::Month { month: month.into(), day: day.map(Into::into), branch: branch.into(), runs: false }.href()
}

/// The link to the commits of a branch, with their runs, this month, which stays of this month
/// as the date changes.
pub fn this_month_runs_href(branch: &str) -> String {
    format!("#/{RUNS}/{THIS_MONTH}/{}", encode(branch, false))
}

/// The link to the commits of a branch, with their runs, over a month or on a day.
pub fn runs_href(month: &str, day: Option<&str>, branch: &str) -> String {
    Route::Month { month: month.into(), day: day.map(Into::into), branch: branch.into(), runs: true }.href()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-08";
    const ONCALL: Claim = Claim { name: "oncall", rest: false };
    const TEST: Claim = Claim { name: "test", rest: true };
    const CLAIMS: [Claim; 2] = [ONCALL, TEST];

    fn section(name: &str, rest: &str) -> Route {
        Route::Section { name: name.into(), rest: rest.into() }
    }

    fn month(month: &str, day: Option<&str>, branch: &str) -> Route {
        Route::Month { month: month.into(), day: day.map(Into::into), branch: branch.into(), runs: false }
    }

    fn week(end: &str, branch: &str) -> Route {
        Route::Days { window: Window::Week, end: end.into(), branch: branch.into() }
    }

    fn days30(end: &str, branch: &str) -> Route {
        Route::Days { window: Window::Days30, end: end.into(), branch: branch.into() }
    }

    fn runs(month: &str, day: Option<&str>, branch: &str) -> Route {
        Route::Month { month: month.into(), day: day.map(Into::into), branch: branch.into(), runs: true }
    }

    #[test]
    fn searches() {
        let route = Route::parse("#/search?q=upstream+fix", TODAY);
        assert_eq!(route, Route::Search { query: "upstream fix".into() });
        assert_eq!(route.href(), "#/search?q=upstream+fix");
    }

    #[test]
    fn all_branches_of_a_month_or_day() {
        for hash in ["#/2026-11", "#/2026-11-05", "#/runs/2026-11", "#/runs/2026-11-05"] {
            let route = Route::parse(hash, TODAY);
            assert!(matches!(&route, Route::Month { branch, .. } if branch.is_empty()), "{hash}");
            assert_eq!(route.href(), hash);
        }
        assert_eq!(month_href("2026-11", Some("2026-11-05"), ""), "#/2026-11-05");
    }

    #[test]
    fn parses_what_it_makes() {
        for route in [
            Route::Year(None),
            Route::Year(Some(2025)),
            section("oncall", ""),
            Route::Branch { year: 2026, branch: "release/v1.40".into() },
            month("2026-11", None, "main"),
            month("2026-11", None, "release/v1.40"),
            month("2026-11", Some("2026-11-05"), "release/v1.40"),
            runs("2026-11", None, "main"),
            section("test", "test/integration:multiplexed_upstream_integration_test"),
            section("test", "contrib/postgres_proxy/filters/network/test:postgres_integration_test"),
            runs("2026-11", Some("2026-11-05"), "release/v1.40"),
            week("2026-11-05", "release/v1.40"),
            days30("2026-11-05", "release/v1.40"),
        ] {
            assert_eq!(Route::parse_among(&route.href(), TODAY, &CLAIMS), route);
        }
    }

    #[test]
    fn anything_else_is_this_year() {
        assert_eq!(Route::parse("", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/2026/", TODAY), Route::Year(Some(2026)));
        assert_eq!(Route::parse("#/nonsense", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/-999", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/+123", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/26-11/main", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/2026-1x/main", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/runs/2026/main", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/runs", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/oncall/main", TODAY), Route::Year(None));
    }

    #[test]
    fn sections_have_what_they_claim() {
        let parse = |hash: &str| Route::parse_among(hash, TODAY, &CLAIMS);
        assert_eq!(parse("#/oncall"), section("oncall", ""));
        assert_eq!(parse("#/oncall/"), section("oncall", ""));
        assert_eq!(parse("#/oncall?view=calendar"), section("oncall", ""));
        assert_eq!(parse("#/test/test/integration:some_test"), section("test", "test/integration:some_test"));
        assert_eq!(parse("#/test/test/integration:some_test?x=1").href(), "#/test/test/integration:some_test");
        assert_eq!(ONCALL.href("").as_deref(), Some("#/oncall"));
        assert_eq!(TEST.href("a:b").as_deref(), Some("#/test/a:b"));
        assert_eq!(TEST.href("@repo//a:b").as_deref(), Some("#/test/@repo//a:b"));
        // Not to what they do not have, which would be nowhere.
        assert_eq!(ONCALL.href("shifts"), None);
        assert_eq!(TEST.href(""), None);
        assert_eq!(TEST.href("/"), None);
        // What is after the name is as it is, whatever is in it.
        for rest in ["a:b?c", "a b:c%20d", "a:b#c", "@repo//a:b+c", "a/b:c&d=e"] {
            let href = TEST.href(rest).unwrap();
            assert!(!href.contains(['?', ' ']), "{href}");
            assert_eq!(parse(&href), section("test", rest), "{href}");
        }
        assert_eq!(parse("#/test/a%3Ab"), section("test", "a:b"));
        // What is not an escape is as it is.
        assert_eq!(parse("#/test/a:b%+fc"), section("test", "a:b%+fc"));
        assert_eq!(parse("#/test/a:b%4"), section("test", "a:b%4"));
        // And elsewhere a path is encoded as it was.
        assert_eq!(encode("a:b@c", false), "a%3Ab%40c");
        // Not what they do not have, nor under where the commits and runs are.
        assert_eq!(parse("#/oncall/main"), Route::Year(None));
        assert_eq!(parse("#/test"), Route::Year(None));
        assert_eq!(parse("#/runs/oncall"), Route::Year(None));
        assert_eq!(parse("#/runs/test/a:b"), Route::Year(None));
        // Nor is anything, which nothing claims.
        assert_eq!(Route::parse("#/oncall", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/test/a:b", TODAY), Route::Year(None));
        // CI's own are as they were, whatever is claimed, and whether or not it can be.
        let taken: Vec<Claim> = ["runs", "search", "week", "this-week", "this-month", "2026", "2026-11"]
            .into_iter()
            .flat_map(|name| [Claim { name, rest: true }, Claim { name, rest: false }])
            .chain(CLAIMS)
            .collect();
        let parse = |hash: &str| Route::parse_among(hash, TODAY, &taken);
        assert_eq!(parse("#/2026-11/main"), month("2026-11", None, "main"));
        assert_eq!(parse("#/2026-11"), month("2026-11", None, ""));
        assert_eq!(parse("#/2026/main"), Route::Branch { year: 2026, branch: "main".into() });
        assert_eq!(parse("#/runs/2026-11/main"), runs("2026-11", None, "main"));
        assert_eq!(parse("#/this-month/main"), month("2026-12", None, "main"));
        assert_eq!(parse("#/week/2026-12-08/main"), week("2026-12-08", "main"));
        assert_eq!(parse("#/this-week/main"), week(TODAY, "main"));
        assert_eq!(parse("#/search?q=x"), Route::Search { query: "x".into() });
        assert_eq!(parse("#/oncall"), section("oncall", ""));
    }

    #[test]
    fn what_can_be_claimed() {
        assert!(ONCALL.allowed() && TEST.allowed());
        for name in ["", "search", "runs", "week", "30-days", "this-week", "last-30-days", "this-month", "this-year", "2026", "2026-11", "On-call", "a/b", "-x"] {
            assert!(!Claim { name, rest: false }.allowed(), "{name}");
        }
        // Whatever each of the windows is under.
        for window in Window::ALL {
            let (dated, of_today) = window.names();
            assert!(!Claim { name: dated, rest: true }.allowed() && !Claim { name: of_today, rest: true }.allowed());
        }
    }

    #[test]
    fn filters_are_not_where_a_page_is() {
        let hash = "#/2026-11/main?workflow=Envoy%2FPublish+and+verify&job=GCC+(test)&allowed=with";
        assert_eq!(Route::parse(hash, TODAY), month("2026-11", None, "main"));
        assert_eq!(
            query(hash),
            vec![
                ("workflow".to_string(), "Envoy/Publish and verify".to_string()),
                ("job".to_string(), "GCC (test)".to_string()),
                ("allowed".to_string(), "with".to_string()),
            ]
        );
        let made = with_query(
            "#/2026-11/main?job=tsan",
            &[("workflow", "Envoy/Publish and verify".into()), ("job", "".into()), ("allowed", "with".into())],
        );
        assert_eq!(made, "#/2026-11/main?workflow=Envoy/Publish+and+verify&allowed=with");
        assert_eq!(query(&made)[0].1, "Envoy/Publish and verify");
        assert_eq!(with_query("#/2026-11/main?job=tsan", &[("job", "".into())]), "#/2026-11/main");
        assert_eq!(query("#/2026-11/main?job=caf%C3%A9&x=%zz"), vec![
            ("job".to_string(), "café".to_string()),
            ("x".to_string(), "%zz".to_string()),
        ]);
        assert!(query("#/2026-11/main").is_empty());
    }

    #[test]
    fn params_are_set_keeping_the_rest_of_the_query() {
        let hash = "#/2026-11/main?fruit/list.sort=-name&job=tsan&fruit/list.q=a+b";
        assert_eq!(with_params(hash, &[("job", "asan".into()), ("workflow", "w".into())]), "#/2026-11/main?fruit/list.sort=-name&job=asan&fruit/list.q=a+b&workflow=w");
        assert_eq!(with_params(hash, &[("job", String::new()), ("workflow", String::new())]), "#/2026-11/main?fruit/list.sort=-name&fruit/list.q=a+b");
        // A filter of the page that keeps itself in the URL leaves what a table keeps there.
        let tables = "#/2026-12/main?junit/t.sort=-name&junit/t.q=foo";
        assert_eq!(with_params(tables, &[("workflow", String::new()), ("job", String::new()), ("allowed", String::new())]), tables);
        assert_eq!(with_params(tables, &[("workflow", "Lint".into()), ("job", String::new())]), "#/2026-12/main?junit/t.sort=-name&junit/t.q=foo&workflow=Lint");
        // Nothing changes, so nothing is written again.
        assert_eq!(with_params("#/a?x=%7e", &[("x", "~".into()), ("y", String::new())]), "#/a?x=%7e");
        assert_eq!(with_params("", &[("y", String::new())]), "");
        // An empty fragment is the first page, so a link made from it stays on the site.
        assert_eq!(with_params("", &[("x", "1".into())]), "#/?x=1");
        assert_eq!(with_params("#", &[("x", "1".into())]), "#/?x=1");
        assert_eq!(with_params("#?y=2", &[("x", "1".into())]), "#/?y=2&x=1");
    }

    #[test]
    fn branches_are_encoded() {
        for branch in ["release/v1.40", "a+b", "a b", "a?b", "a#b", "a&b", "a%b", "ünï"] {
            for runs in [false, true] {
                let route = Route::Month { month: "2026-11".into(), day: None, branch: branch.into(), runs };
                assert_eq!(Route::parse(&route.href(), TODAY), route, "{branch}");
            }
            let route = Route::Branch { year: 2026, branch: branch.into() };
            assert_eq!(Route::parse(&route.href(), TODAY), route, "{branch}");
            for route in [week("2026-11-05", branch), days30("2026-11-05", branch)] {
                assert_eq!(Route::parse(&route.href(), TODAY), route, "{branch}");
            }
        }
        assert_eq!(month_href("2026-11", None, "release/v1.40"), "#/2026-11/release/v1.40");
        assert_eq!(month_href("2026-11", None, "a?b"), "#/2026-11/a%3Fb");
    }

    #[test]
    fn only_dates_there_are() {
        assert_eq!(Route::parse("#/2026-13/main", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/2026-00", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/2026-02-30/main", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/runs//main", TODAY), Route::Year(None));
    }

    #[test]
    fn days_are_of_their_month() {
        assert_eq!(Route::parse("#/2026-11-05/main", TODAY), month("2026-11", Some("2026-11-05"), "main"));
        assert_eq!(month_href("2026-11", Some("2026-11-05"), "main"), "#/2026-11-05/main");
        assert_eq!(month_href("2026-11", None, "release/v1.40"), "#/2026-11/release/v1.40");
        assert_eq!(runs_href("2026-11", Some("2026-11-05"), "main"), "#/runs/2026-11-05/main");
        assert_eq!(Route::parse("#/runs/2026-11/main?status=bad", TODAY), runs("2026-11", None, "main"));
    }

    #[test]
    fn this_month_and_year_are_of_today() {
        assert_eq!(Route::parse("#/runs/this-month/main", TODAY), runs("2026-12", None, "main"));
        assert_eq!(Route::parse("#/this-month/release/v1.40", TODAY), month("2026-12", None, "release/v1.40"));
        assert_eq!(Route::parse("#/runs/this-month/release/v1.40/", TODAY), runs("2026-12", None, "release/v1.40"));
        assert_eq!(Route::parse("#/this-year/release/v1.40", TODAY), Route::Branch { year: 2026, branch: "release/v1.40".into() });
        assert_eq!(Route::parse("#/this-month", TODAY), month("2026-12", None, ""));
        assert_eq!(Route::parse("#/runs/this-month", TODAY), runs("2026-12", None, ""));
        assert_eq!(Route::parse("#/this-year", TODAY), Route::Year(Some(2026)));
        assert_eq!(Route::parse("#/this-month/main?workflow=x", TODAY), month("2026-12", None, "main"));
        assert_eq!(Route::parse("#/this-month/main", "2027-01-01"), month("2027-01", None, "main"));
        // As they are only of today, they are linked to by their dates.
        assert_eq!(Route::parse("#/runs/this-month/main", TODAY).href(), "#/runs/2026-12/main");
    }

    #[test]
    fn this_month_and_year_are_not_anything_else() {
        assert_eq!(Route::parse("#/runs/this-year/main", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/this-day/main", TODAY), Route::Year(None));
        assert_eq!(Route::parse("#/2026/this-month", TODAY), Route::Branch { year: 2026, branch: "this-month".into() });
        assert_eq!(Route::parse("#/this-month/main", ""), Route::Year(None));
        assert_eq!(Route::parse("#/this-year", "soon"), Route::Year(None));
    }

    #[test]
    fn a_week_is_to_a_day_or_today() {
        assert_eq!(Route::parse("#/week/2026-12-08/main", TODAY), week("2026-12-08", "main"));
        assert_eq!(Route::parse("#/week/2027-01-03/release/v1.40?status=bad", TODAY), week("2027-01-03", "release/v1.40"));
        assert_eq!(Route::parse("#/this-week/release/v1.40", TODAY), week("2026-12-08", "release/v1.40"));
        assert_eq!(Route::parse("#/this-week/main/", "2027-01-01"), week("2027-01-01", "main"));
        assert_eq!(Route::parse("#/this-week/main", TODAY).href(), "#/week/2026-12-08/main");
        // Only of a branch, and a day there is.
        for hash in ["#/this-week", "#/week", "#/week/2026-12-08", "#/week/2026-12/main", "#/week/2026-02-30/main", "#/runs/this-week/main"] {
            assert_eq!(Route::parse(hash, TODAY), Route::Year(None), "{hash}");
        }
        assert_eq!(Route::parse("#/this-week/main", ""), Route::Year(None));
    }

    #[test]
    fn thirty_days_are_to_a_day_or_today() {
        assert_eq!(Route::parse("#/30-days/2026-12-01/release/v1.40", TODAY), days30("2026-12-01", "release/v1.40"));
        assert_eq!(Route::parse("#/last-30-days/release/v1.40", TODAY), days30("2026-12-08", "release/v1.40"));
        assert_eq!(Route::parse("#/last-30-days/main", TODAY).href(), "#/30-days/2026-12-08/main");
        for hash in ["#/last-30-days", "#/30-days/2026-12-08", "#/30-days/soon/main", "#/runs/last-30-days/main"] {
            assert_eq!(Route::parse(hash, TODAY), Route::Year(None), "{hash}");
        }
    }

    #[test]
    fn links_of_today_stay_of_today() {
        for branch in ["main", "release/v1.40", "a?b"] {
            assert_eq!(Route::parse(&Window::Week.today_href(branch), TODAY), week(TODAY, branch));
            assert_eq!(Route::parse(&Window::Days30.today_href(branch), TODAY), days30(TODAY, branch));
            assert_eq!(Route::parse(&this_month_runs_href(branch), TODAY), runs("2026-12", None, branch));
        }
        assert_eq!(Window::Week.today_href("release/v1.40"), "#/this-week/release/v1.40");
        assert_eq!(Window::Days30.today_href("main"), "#/last-30-days/main");
        assert_eq!(this_month_runs_href("main"), "#/runs/this-month/main");
    }

    #[test]
    fn windows_are_shown_with_their_last_day() {
        assert_eq!(Window::Week.to("2026-12-01"), "7 days to Tue 1 Dec");
        assert_eq!(Window::Days30.to("2026-12-08"), "30 days to Tue 8 Dec");
    }

    #[test]
    fn a_site_with_a_first_page_has_none_of_ci() {
        let claims = [Claim { name: "oncall", rest: false }, Claim { name: "test", rest: true }];
        let at = |hash: &str, home| Route::parse_among(hash, TODAY, &claims).homed(home, &claims);
        let first = Route::Section { name: "oncall".into(), rest: String::new() };
        for hash in ["", "#/", "#/?list=x", "#/oncall", "#/2026", "#/2026-11/main", "#/runs/2026-11/main", "#/search?q=x", "#/this-week/main", "#/nonsense"] {
            assert_eq!(at(hash, Some("oncall")), first, "{hash}");
        }
        // Other sections are where they were.
        assert_eq!(at("#/test/a:b", Some("oncall")), Route::Section { name: "test".into(), rest: "a:b".into() });
        // Without one, or while nothing claims it, or if it is no page by itself, nothing moves.
        for home in [None, Some("absent"), Some("test")] {
            for hash in ["", "#/2026-11/main", "#/search?q=x", "#/oncall"] {
                assert_eq!(at(hash, home), Route::parse_among(hash, TODAY, &claims), "{hash} {home:?}");
            }
        }
    }
}
