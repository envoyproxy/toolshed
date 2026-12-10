//! How the review of each open pull request is going, as GitHub's GraphQL API gives it: how much
//! has been said of it, whether it is approved, and how its CI is going. Only that is kept, and
//! who approved it, or asked for changes, by their logins.

use super::tasks::is_github_login;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Whether a pull request is approved, as GitHub decides it.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

/// How the CI of a pull request is going: that it cannot be merged as it conflicts, or else how
/// the checks of its latest commit are, all of them at once.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ci {
    Conflicting,
    Failing,
    Waiting,
    Passing,
}

impl Ci {
    /// Of what GraphQL gives of a pull request, if it was asked: `mergeable`, and the
    /// `commits(last: 1) { nodes { commit { statusCheckRollup { state contexts } } } }` of it,
    /// which has no state if it has no checks, so then, unless it conflicts, nothing is said.
    /// What failed only of the checks which are `waiting`, as they wait on somebody, such as to
    /// approve it, is waiting, if all of what failed is known, as its contexts are.
    fn of(node: &serde_json::Value, waiting: &[String]) -> Option<Ci> {
        if node.get("mergeable").and_then(|m| m.as_str()) == Some("CONFLICTING") {
            return Some(Ci::Conflicting);
        }
        let rollup = node.pointer("/commits/nodes/0/commit/statusCheckRollup")?;
        match rollup.get("state")?.as_str()? {
            "FAILURE" | "ERROR" if Ci::only_waiting(rollup, waiting) => Some(Ci::Waiting),
            "FAILURE" | "ERROR" => Some(Ci::Failing),
            "PENDING" | "EXPECTED" => Some(Ci::Waiting),
            "SUCCESS" => Some(Ci::Passing),
            _ => None,
        }
    }

    /// Whether all that failed of the checks is of those which are `waiting`: which is only known
    /// if they were all given, and some failed.
    fn only_waiting(rollup: &serde_json::Value, waiting: &[String]) -> bool {
        if waiting.is_empty() || rollup.pointer("/contexts/pageInfo/hasNextPage").and_then(|more| more.as_bool()) != Some(false) {
            return false;
        }
        let Some(contexts) = rollup.pointer("/contexts/nodes").and_then(|nodes| nodes.as_array()) else {
            return false;
        };
        // A check run is named, and has a conclusion once it is done; a status, of a context.
        let failed = |context: &serde_json::Value| {
            let of = |key: &str| context.get(key).and_then(|value| value.as_str());
            match (of("conclusion"), of("state")) {
                (Some(conclusion), _) => !matches!(conclusion, "SUCCESS" | "NEUTRAL" | "SKIPPED"),
                (None, Some(state)) => matches!(state, "FAILURE" | "ERROR"),
                (None, None) => false,
            }
        };
        let is_waiting = |context: &serde_json::Value| {
            let name = context.get("name").or_else(|| context.get("context")).and_then(|name| name.as_str());
            name.is_some_and(|name| waiting.iter().any(|check| check == name))
        };
        let mut failing = contexts.iter().filter(|context| failed(context)).peekable();
        failing.peek().is_some() && failing.all(is_waiting)
    }
}

/// How the review of a pull request is going.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    /// How many comments, and threads of review, there are of it.
    pub comments: u32,
    pub decision: Option<Decision>,
    pub approved_by: Vec<String>,
    pub changes_by: Vec<String>,
    /// How its CI is going, if that was asked, and is known.
    pub ci: Option<Ci>,
}

/// The reviews of the pull requests, by their numbers, from what `gh api graphql --paginate`
/// gives of `pullRequests { nodes { number reviewDecision comments { totalCount }
/// reviewThreads { totalCount } latestOpinionatedReviews { pageInfo { hasNextPage } nodes { state author { login } } } } }`,
/// and, if it is asked, as it need not be, `mergeable commits(last: 1) { nodes { commit { statusCheckRollup { state
/// contexts(first: 50) { pageInfo { hasNextPage } nodes { ... on CheckRun { name conclusion } ... on StatusContext { context state } } } } } } }`
/// of a repository: a page after another; or none, if nothing was given, as they need not be.
/// GitHub often cannot give all of it, which it says, beside what it can: then what it could not
/// is `warned` of, and of each pull request, only what it gave all of is kept, so of the rest
/// nothing is said, rather than that they have no comments; and if none of it could be given,
/// none are said. Only if what is given is not what it would be is it not read.
pub fn reviews(text: &str, waiting: &[String], warned: &mut Vec<String>) -> Result<Option<BTreeMap<u64, Review>>, String> {
    if text.trim().is_empty() {
        warned.push("There are no reviews, so none are said".into());
        return Ok(None);
    }
    let (mut found, mut had, mut failed, mut more, mut pages) = (BTreeMap::new(), false, false, false, 0);
    for page in serde_json::Deserializer::from_str(text).into_iter::<serde_json::Value>() {
        // What is cut short, after what was given, is left, and warned of.
        let page = match page {
            Ok(page) => page,
            Err(e) if pages > 0 => {
                warned.push(format!("The rest of the reviews could not be read, so some are not said: {e}"));
                more = false;
                failed = true;
                break;
            }
            Err(e) => return Err(format!("The reviews are not JSON: {e}")),
        };
        pages += 1;
        // What GraphQL could not give is said beside what it could, which is then not all of it.
        // As is what GitHub says in place of a page it could not give at all, as when it is
        // asked too often.
        let errors = page.get("errors").and_then(|errors| errors.as_array()).filter(|errors| !errors.is_empty());
        let refused = page.get("message").and_then(|message| message.as_str()).filter(|_| page.get("data").is_none());
        let said: Option<Vec<&str>> = match (errors, refused) {
            (Some(errors), _) => Some(errors.iter().filter_map(|error| error.get("message").and_then(|m| m.as_str())).collect()),
            (None, Some(message)) => Some(vec![message]),
            (None, None) => None,
        };
        if let Some(said) = &said {
            failed = true;
            warned.push(format!("Some of the reviews could not be fetched: {}", said.join("; ")));
        }
        let errors = said;
        let Some(nodes) = page.pointer("/data/repository/pullRequests/nodes").and_then(|nodes| nodes.as_array()) else {
            if errors.is_some() {
                continue;
            }
            return Err("The reviews are not of the pull requests of a repository".into());
        };
        had = true;
        // Whether there are pages after it, as there are none if it is the last.
        more = page.pointer("/data/repository/pullRequests/pageInfo/hasNextPage").and_then(|more| more.as_bool()) == Some(true);
        for node in nodes {
            if let Some((number, review)) = review(node, waiting, errors.is_some()) {
                // Who reviewed it, of more than were fetched, is not all of them.
                if node.pointer("/latestOpinionatedReviews/pageInfo/hasNextPage").and_then(|more| more.as_bool()) == Some(true) {
                    warned.push(format!("Not all of the reviews of #{number} were fetched, so not all who reviewed it are said"));
                }
                // Given twice, as what was paged through changed as it was.
                if found.insert(number, review).is_some() {
                    warned.push(format!("The reviews of #{number} were given twice, as they changed as they were fetched, so some may be left out"));
                }
            } else if let Some(number) = node.get("number").and_then(|n| n.as_u64()) {
                warned.push(format!("The reviews of #{number} could not all be fetched, so none are said"));
            } else {
                warned.push("Some of the reviews are not of any pull request, so they are left out".into());
            }
        }
    }
    // Those of the pages after the last given are not, of which nothing is said.
    if more {
        warned.push("Not all of the pages of reviews were given, so some pull requests' are not said".into());
    }
    // If none could be, none are said, as if none were given.
    if !had && failed {
        warned.push("None of the reviews could be fetched, so none are said".into());
        return Ok(None);
    }
    Ok(Some(found))
}

/// The review of a pull request, if all of it was given: if it was not, as GraphQL gives what it
/// could not as null, or leaves it out, nothing. Whether it was asked for, and not needed, is not
/// known of the decision, if anything could not be given, `failing`, so then nor is that.
fn review(node: &serde_json::Value, waiting: &[String], failing: bool) -> Option<(u64, Review)> {
    let number = node.get("number").and_then(|n| n.as_u64())?;
    let count = |at: &str| node.pointer(at).and_then(|n| n.as_u64()).and_then(|n| u32::try_from(n).ok());
    let comments = count("/comments/totalCount")?.saturating_add(count("/reviewThreads/totalCount")?);
    let decision = match node.get("reviewDecision")? {
        serde_json::Value::Null if !failing => None,
        decision => Some(match decision.as_str()? {
            "APPROVED" => Decision::Approved,
            "CHANGES_REQUESTED" => Decision::ChangesRequested,
            "REVIEW_REQUIRED" => Decision::ReviewRequired,
            _ => return None,
        }),
    };
    let reviews = node.pointer("/latestOpinionatedReviews/nodes").and_then(|nodes| nodes.as_array())?;
    let by = |state: &str| -> Vec<String> {
        reviews
            .iter()
            .filter(|review| review.get("state").and_then(|s| s.as_str()) == Some(state))
            .filter_map(|review| review.pointer("/author/login").and_then(|login| login.as_str()))
            .filter(|login| is_github_login(login))
            .map(String::from)
            .collect()
    };
    Some((number, Review { comments, decision, approved_by: by("APPROVED"), changes_by: by("CHANGES_REQUESTED"), ci: Ci::of(node, waiting) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_how_it_is_going_is_kept() {
        let page = |nodes: &str| format!(r#"{{"data": {{"repository": {{"pullRequests": {{"pageInfo": {{"hasNextPage": true}}, "nodes": [{nodes}]}}}}}}}}"#);
        let whole = |number: u32, decision: &str| {
            format!(r#"{{"number": {number}, "reviewDecision": {decision}, "comments": {{"totalCount": 1}}, "reviewThreads": {{"totalCount": 0}}, "latestOpinionatedReviews": {{"nodes": []}}}}"#)
        };
        let text = page(
            r#"{"number": 1, "reviewDecision": "APPROVED", "comments": {"totalCount": 3}, "reviewThreads": {"totalCount": 2},
                "latestOpinionatedReviews": {"nodes": [{"state": "APPROVED", "author": {"login": "ann"}},
                                                       {"state": "APPROVED", "author": {"login": "<b>x</b>"}},
                                                       {"state": "CHANGES_REQUESTED", "author": {"login": "bob"}},
                                                       {"state": "COMMENTED", "author": {"login": "cat"}},
                                                       {"state": "APPROVED", "author": null}]}, "body": "anything"}"#,
        );
        let last = page(&format!(
            r#"{}, {}, {{"number": 4, "reviewDecision": "APPROVED", "comments": {{"totalCount": 5}}}}, {{"number": 5}}, {{"title": "no number"}}"#,
            whole(2, "null"),
            whole(3, r#""REVIEW_REQUIRED""#)
        ))
        .replace(r#""hasNextPage": true"#, r#""hasNextPage": false"#);
        // That pages after the last given are not, as it says there are more, is warned of.
        let mut warned = Vec::new();
        reviews(&text, &[], &mut warned).unwrap().unwrap();
        assert_eq!(warned, vec!["Not all of the pages of reviews were given, so some pull requests' are not said"]);
        let text = text + &last;
        let mut warned = Vec::new();
        let found = reviews(&text, &[], &mut warned).unwrap().unwrap();
        assert_eq!(
            found[&1],
            Review { comments: 5, decision: Some(Decision::Approved), approved_by: vec!["ann".into()], changes_by: vec!["bob".into()], ci: None }
        );
        assert_eq!(found[&2], Review { comments: 1, ..Review::default() });
        assert_eq!((found[&3].comments, found[&3].decision), (1, Some(Decision::ReviewRequired)));
        // Not those of which not all is given, as it is not known, which is warned of.
        assert_eq!(found.keys().copied().collect::<Vec<_>>(), vec![1, 2, 3]);
        assert_eq!(
            warned,
            vec![
                "The reviews of #4 could not all be fetched, so none are said",
                "The reviews of #5 could not all be fetched, so none are said",
                "Some of the reviews are not of any pull request, so they are left out"
            ]
        );
        assert_eq!(serde_json::to_string(&Decision::ChangesRequested).unwrap(), "\"changes_requested\"");
        // Nothing, if none were given, as they need not be, which is warned of.
        let mut warned = Vec::new();
        assert_eq!(reviews(" \n", &[], &mut warned), Ok(None));
        assert_eq!(warned, vec!["There are no reviews, so none are said"]);
        assert!(reviews("{", &[], &mut Vec::new()).unwrap_err().starts_with("The reviews are not JSON"));
        assert_eq!(reviews("[]", &[], &mut Vec::new()).unwrap_err(), "The reviews are not of the pull requests of a repository");
    }

    #[test]
    fn how_ci_is_going_is_kept_if_asked() {
        let node = |mergeable: &str, state: &str| {
            let text = format!(
                r#"{{"number": 1, "mergeable": {mergeable}, "commits": {{"nodes": [{{"commit": {{"statusCheckRollup": {state}}}}}]}},
                    "reviewDecision": null, "comments": {{"totalCount": 0}}, "reviewThreads": {{"totalCount": 0}}, "latestOpinionatedReviews": {{"nodes": []}}}}"#
            );
            let page = format!(r#"{{"data": {{"repository": {{"pullRequests": {{"nodes": [{text}]}}}}}}}}"#);
            reviews(&page, &[], &mut Vec::new()).unwrap().unwrap()[&1].ci
        };
        let state = |state: &str| format!(r#"{{"state": "{state}"}}"#);
        // That it conflicts, whatever its checks are, as it cannot be merged as it is.
        assert_eq!(node(r#""CONFLICTING""#, &state("SUCCESS")), Some(Ci::Conflicting));
        assert_eq!(node(r#""CONFLICTING""#, "null"), Some(Ci::Conflicting));
        // Else how its checks are, all at once, whether or not it is known if it conflicts.
        for (rollup, ci) in [("FAILURE", Ci::Failing), ("ERROR", Ci::Failing), ("PENDING", Ci::Waiting), ("EXPECTED", Ci::Waiting), ("SUCCESS", Ci::Passing)] {
            assert_eq!(node(r#""MERGEABLE""#, &state(rollup)), Some(ci), "{rollup}");
            assert_eq!(node(r#""UNKNOWN""#, &state(rollup)), Some(ci), "{rollup}");
        }
        // Nothing, if it has no checks, or they are what is not known.
        assert_eq!(node(r#""MERGEABLE""#, "null"), None);
        assert_eq!(node(r#""MERGEABLE""#, &state("NEW")), None);
        // Nor if it was not asked, as it need not be.
        let page = r#"{"data": {"repository": {"pullRequests": {"nodes": [{"number": 1, "reviewDecision": null, "comments": {"totalCount": 0},
            "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": {"nodes": []}}]}}}}"#;
        assert_eq!(reviews(page, &[], &mut Vec::new()).unwrap().unwrap()[&1].ci, None);
        assert_eq!(serde_json::to_string(&Ci::Conflicting).unwrap(), "\"conflicting\"");
        // What failed only of the checks which wait on somebody is waiting, if all of them are known.
        let checked = |contexts: &str, more: bool| {
            let text = format!(
                r#"{{"data": {{"repository": {{"pullRequests": {{"nodes": [{{"number": 1, "mergeable": "UNKNOWN",
                    "commits": {{"nodes": [{{"commit": {{"statusCheckRollup": {{"state": "FAILURE", "contexts": {{"pageInfo": {{"hasNextPage": {more}}}, "nodes": [{contexts}]}}}}}}}}]}},
                    "reviewDecision": null, "comments": {{"totalCount": 0}}, "reviewThreads": {{"totalCount": 0}}, "latestOpinionatedReviews": {{"nodes": []}}}}]}}}}}}}}"#
            );
            let waiting = ["authorize".to_string()];
            (reviews(&text, &waiting, &mut Vec::new()).unwrap().unwrap()[&1].ci, reviews(&text, &[], &mut Vec::new()).unwrap().unwrap()[&1].ci)
        };
        let authorize = r#"{"name": "authorize", "conclusion": "FAILURE"}, {"name": "build", "conclusion": "SUCCESS"}, {"name": "test", "conclusion": null}"#;
        assert_eq!(checked(authorize, false), (Some(Ci::Waiting), Some(Ci::Failing)));
        // Not if anything else failed, of runs or statuses, or was cancelled, or it is not known.
        for other in [r#"{"name": "build", "conclusion": "FAILURE"}"#, r#"{"name": "test", "conclusion": "CANCELLED"}"#, r#"{"context": "ci/x", "state": "ERROR"}"#] {
            assert_eq!(checked(&format!("{authorize}, {other}"), false).0, Some(Ci::Failing), "{other}");
        }
        assert_eq!(checked(authorize, true).0, Some(Ci::Failing));
        assert_eq!(checked(r#"{"name": "build", "conclusion": "SUCCESS"}"#, false).0, Some(Ci::Failing));
        assert_eq!(checked(r#"{"context": "authorize", "state": "FAILURE"}"#, false).0, Some(Ci::Waiting));
    }

    #[test]
    fn what_github_could_not_give_is_warned_of() {
        let failed = r#"{"errors": [{"message": "Something went wrong"}], "data": {"repository": {"pullRequests": {"nodes": [
            {"number": 1, "reviewDecision": "APPROVED", "comments": {"totalCount": 2}, "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": {"nodes": []}},
            {"number": 2, "reviewDecision": null, "comments": {"totalCount": 2}, "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": {"nodes": []}},
            {"number": 3, "reviewDecision": "APPROVED", "comments": null, "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": {"nodes": []}},
            {"number": 4, "reviewDecision": "APPROVED", "comments": {"totalCount": 2}, "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": null},
            null]}}}}"#;
        // What is whole is kept, and else nothing, as a decision which is null may be one which
        // could not be given; and what could not be is warned of.
        let mut warned = Vec::new();
        let found = reviews(failed, &[], &mut warned).unwrap().unwrap();
        assert_eq!(found.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert_eq!(warned[0], "Some of the reviews could not be fetched: Something went wrong");
        assert_eq!(warned.len(), 5);
        // As are pages of which nothing could be given, beside those of which something could.
        let nothing = r#"{"errors": [{"message": "Timeout"}], "data": null}"#;
        let mut warned = Vec::new();
        assert_eq!(reviews(&format!("{failed}{nothing}"), &[], &mut warned).unwrap().unwrap(), found);
        assert_eq!(warned.last().map(String::as_str), Some("Some of the reviews could not be fetched: Timeout"));
        // And if none could be, none are said, as if none were given, which is warned of.
        let mut warned = Vec::new();
        assert_eq!(reviews(nothing, &[], &mut warned), Ok(None));
        assert_eq!(warned, vec!["Some of the reviews could not be fetched: Timeout", "None of the reviews could be fetched, so none are said"]);
        // As is what GitHub says in place of a page, beside those it gave.
        let refused = r#"{"message": "API rate limit exceeded", "documentation_url": "https://docs.github.com"}"#;
        let mut warned = Vec::new();
        assert_eq!(reviews(&format!("{failed}{refused}"), &[], &mut warned).unwrap().unwrap(), found);
        assert_eq!(warned.last().map(String::as_str), Some("Some of the reviews could not be fetched: API rate limit exceeded"));
        let mut warned = Vec::new();
        assert_eq!(reviews(r#"{"message": "Bad credentials"}"#, &[], &mut warned), Ok(None));
        assert_eq!(warned, vec!["Some of the reviews could not be fetched: Bad credentials", "None of the reviews could be fetched, so none are said"]);
        // And that not all who reviewed one were fetched.
        let more = failed.replacen(r#""latestOpinionatedReviews": {"nodes": []}"#, r#""latestOpinionatedReviews": {"pageInfo": {"hasNextPage": true}, "nodes": []}"#, 1);
        let mut warned = Vec::new();
        reviews(&more, &[], &mut warned).unwrap();
        assert!(warned.contains(&"Not all of the reviews of #1 were fetched, so not all who reviewed it are said".to_string()), "{warned:?}");
        // Nor is anything warned of if there were no errors.
        let mut warned = Vec::new();
        let none = failed.replacen(r#""errors": [{"message": "Something went wrong"}]"#, r#""errors": []"#, 1);
        assert_eq!(reviews(&none, &[], &mut warned).unwrap().unwrap().keys().copied().collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(warned.len(), 3, "{warned:?}");
    }
}
