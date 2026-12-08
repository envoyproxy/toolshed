//! Where the site is, as the fragment of its URL, as it is served as files from a bucket and
//! nothing can route paths to it.
//!
//! - `#/` and `#/2026` are a year.
//! - `#/2026/main` is a branch over a year.
//! - `#/test/test/integration:some_test` is a test target, `//test/integration:some_test`.
//! - `#/runs/2026-11/main` and `#/runs/2026-11-05/main` are the commits of a branch, with their
//!   runs, over a month or on a day.
//! - `#/2026-11/main` is a branch in a month, and `#/2026-11-05/release/v1.40` a branch on a day.
//! - `#/search?q=abc1234` is the commits found by the start of their sha, or words of their title.
//! - `#/oncall` is who is on-call, and what they have to do, `#/oncall?view=calendar` the
//!   rotation as a calendar of this month, `#/oncall?month=2027-01` of another, and
//!   `#/oncall?view=shifts` as a list of shifts.
//! - `#/2026-11` and `#/2026-11-05` are all the branches in a month or on a day, which is a
//!   branch whose name is empty.

#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// A year, or this one.
    Year(Option<i32>),
    /// A branch over a year.
    Branch { year: i32, branch: String },
    /// A test target, as Bazel names it.
    Test { target: String },
    /// The commits which match what is searched for.
    Search { query: String },
    /// Who is on-call, and who will be.
    Oncall,
    /// A branch, over a month or on one of its days.
    Month { month: String, day: Option<String>, branch: String, runs: bool },
}

use crate::model::{is_day, is_month};

fn is_date(text: &str, len: usize) -> bool {
    if len == 7 { is_month(text) } else { is_day(text) }
}

impl Route {
    pub fn parse(hash: &str) -> Route {
        let path = hash.trim_start_matches('#');
        let path = path.split_once('?').map_or(path, |(path, _)| path).trim_matches('/');
        let (first, rest) = path.split_once('/').unwrap_or((path, ""));
        if first == "search" && rest.is_empty() {
            let query = query(hash).into_iter().find(|(name, _)| name == "q").map(|(_, v)| v).unwrap_or_default();
            return Route::Search { query };
        }
        if first == "oncall" && rest.is_empty() {
            return Route::Oncall;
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
            return Route::Year(first.parse().ok().filter(|_| first.len() == 4));
        }
        if first == "test" {
            return Route::Test { target: format!("//{rest}") };
        }
        if first == "runs" {
            return match Route::parse(rest) {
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

    pub fn href(&self) -> String {
        match self {
            Route::Year(None) => "#/".into(),
            Route::Year(Some(year)) => format!("#/{year}"),
            Route::Branch { year, branch } => format!("#/{year}/{}", encode(branch, false)),
            Route::Test { target } => format!("#/test/{}", target.trim_start_matches('/')),
            Route::Search { query } => with_query("#/search", &[("q", query.clone())]),
            Route::Oncall => "#/oncall".into(),
            Route::Month { month, day, branch, runs } => format!(
                "#/{}{}{}{}",
                if *runs { "runs/" } else { "" },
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

/// Encodes a value of the query, in which a space is `+`, or a path, a branch's, in which `+`
/// is itself.
pub fn encode(text: &str, query: bool) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b'(' | b')' => {
                (b as char).to_string()
            }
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
            b'%' if i + 3 <= bytes.len() => {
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

/// The link to the commits of a branch, with their runs, over a month or on a day.
pub fn runs_href(month: &str, day: Option<&str>, branch: &str) -> String {
    Route::Month { month: month.into(), day: day.map(Into::into), branch: branch.into(), runs: true }.href()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn month(month: &str, day: Option<&str>, branch: &str) -> Route {
        Route::Month { month: month.into(), day: day.map(Into::into), branch: branch.into(), runs: false }
    }

    fn runs(month: &str, day: Option<&str>, branch: &str) -> Route {
        Route::Month { month: month.into(), day: day.map(Into::into), branch: branch.into(), runs: true }
    }

    #[test]
    fn searches() {
        let route = Route::parse("#/search?q=upstream+fix");
        assert_eq!(route, Route::Search { query: "upstream fix".into() });
        assert_eq!(route.href(), "#/search?q=upstream+fix");
    }

    #[test]
    fn all_branches_of_a_month_or_day() {
        for hash in ["#/2026-11", "#/2026-11-05", "#/runs/2026-11", "#/runs/2026-11-05"] {
            let route = Route::parse(hash);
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
            Route::Oncall,
            Route::Branch { year: 2026, branch: "release/v1.40".into() },
            month("2026-11", None, "main"),
            month("2026-11", None, "release/v1.40"),
            month("2026-11", Some("2026-11-05"), "release/v1.40"),
            runs("2026-11", None, "main"),
            Route::Test { target: "//test/integration:multiplexed_upstream_integration_test".into() },
            Route::Test { target: "//contrib/postgres_proxy/filters/network/test:postgres_integration_test".into() },
            runs("2026-11", Some("2026-11-05"), "release/v1.40"),
        ] {
            assert_eq!(Route::parse(&route.href()), route);
        }
    }

    #[test]
    fn anything_else_is_this_year() {
        assert_eq!(Route::parse(""), Route::Year(None));
        assert_eq!(Route::parse("#"), Route::Year(None));
        assert_eq!(Route::parse("#/2026/"), Route::Year(Some(2026)));
        assert_eq!(Route::parse("#/nonsense"), Route::Year(None));
        assert_eq!(Route::parse("#/26-11/main"), Route::Year(None));
        assert_eq!(Route::parse("#/2026-1x/main"), Route::Year(None));
        assert_eq!(Route::parse("#/runs/2026/main"), Route::Year(None));
        assert_eq!(Route::parse("#/runs"), Route::Year(None));
        assert_eq!(Route::parse("#/oncall/main"), Route::Year(None));
    }

    #[test]
    fn filters_are_not_where_a_page_is() {
        let hash = "#/2026-11/main?workflow=Envoy%2FPublish+and+verify&job=GCC+(test)&allowed=with";
        assert_eq!(Route::parse(hash), month("2026-11", None, "main"));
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
    fn branches_are_encoded() {
        for branch in ["release/v1.40", "a+b", "a b", "a?b", "a#b", "a&b", "a%b", "ünï"] {
            for runs in [false, true] {
                let route = Route::Month { month: "2026-11".into(), day: None, branch: branch.into(), runs };
                assert_eq!(Route::parse(&route.href()), route, "{branch}");
            }
            let route = Route::Branch { year: 2026, branch: branch.into() };
            assert_eq!(Route::parse(&route.href()), route, "{branch}");
        }
        assert_eq!(month_href("2026-11", None, "release/v1.40"), "#/2026-11/release/v1.40");
        assert_eq!(month_href("2026-11", None, "a?b"), "#/2026-11/a%3Fb");
    }

    #[test]
    fn only_dates_there_are() {
        assert_eq!(Route::parse("#/2026-13/main"), Route::Year(None));
        assert_eq!(Route::parse("#/2026-00"), Route::Year(None));
        assert_eq!(Route::parse("#/2026-02-30/main"), Route::Year(None));
        assert_eq!(Route::parse("#/runs//main"), Route::Year(None));
    }

    #[test]
    fn days_are_of_their_month() {
        assert_eq!(Route::parse("#/2026-11-05/main"), month("2026-11", Some("2026-11-05"), "main"));
        assert_eq!(month_href("2026-11", Some("2026-11-05"), "main"), "#/2026-11-05/main");
        assert_eq!(month_href("2026-11", None, "release/v1.40"), "#/2026-11/release/v1.40");
        assert_eq!(runs_href("2026-11", Some("2026-11-05"), "main"), "#/runs/2026-11-05/main");
        assert_eq!(Route::parse("#/runs/2026-11/main?status=bad"), runs("2026-11", None, "main"));
    }
}
