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
/// the checks of its latest commit are: failing, waiting on somebody, as to approve them, not
/// run, though nothing is running, so to be run again, running, or passing.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Ci {
    Conflicting,
    Failing,
    Waiting,
    NotRun,
    Running,
    Passing,
}

/// Which checks say how the CI of a pull request is going, as a project has them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CiChecks {
    /// Those which wait on somebody, such as to approve the CI, and fail if nobody does: while
    /// any of them has not passed, and nothing else failed, the CI is waiting.
    pub waiting: Vec<String>,
    /// Those which are required of pull requests into a branch, as `(branch, check)`: while any
    /// of them has not been reported, the CI has not all run, so it is running, if anything is,
    /// or else was not run.
    pub required: Vec<(String, String)>,
}

/// A check of a commit, as GraphQL gives a context of its status: a check run, which is named,
/// has a status, a conclusion once it is done, when it started, if it has, and what made it, as
/// the app and workflow of its check suite; or a status, of a context, and its state.
struct Context<'a> {
    name: Option<&'a str>,
    run: bool,
    by: (Option<i64>, Option<i64>),
    started: Option<&'a str>,
    failed: bool,
    finished: bool,
}

impl<'a> Context<'a> {
    fn of(context: &'a serde_json::Value) -> Context<'a> {
        let of = |key: &str| context.get(key).and_then(|value| value.as_str());
        let run = context.get("name").is_some();
        let (failed, finished) = match (of("conclusion"), of("state")) {
            (Some(conclusion), _) => (!matches!(conclusion, "SUCCESS" | "NEUTRAL" | "SKIPPED"), true),
            (None, Some(state)) => (matches!(state, "FAILURE" | "ERROR"), !matches!(state, "PENDING" | "EXPECTED")),
            (None, None) => (false, false),
        };
        let finished = finished && of("status").is_none_or(|status| status == "COMPLETED");
        let id = |pointer: &str| context.pointer(pointer).and_then(|id| id.as_i64());
        let by = (id("/checkSuite/app/databaseId"), id("/checkSuite/workflowRun/workflow/databaseId"));
        Context { name: of("name").or_else(|| of("context")), run, by, started: of("startedAt"), failed, finished }
    }

    /// Whether this is a run of the same check as `other`, of the same name and made by the same
    /// app and workflow, but an earlier one, so is done with: one that has not started is the
    /// latest.
    fn before(&self, other: &Context) -> bool {
        self.run && other.run && self.name.is_some() && self.name == other.name && self.by == other.by && match (self.started, other.started) {
            (Some(started), Some(other)) => started < other,
            (Some(_), None) => true,
            (None, _) => false,
        }
    }
}

impl Ci {
    /// Of what GraphQL gives of a pull request, if it was asked: `mergeable`, `baseRefName`, and
    /// the `commits(last: 1) { nodes { commit { statusCheckRollup { state contexts } } } }` of
    /// it, which has no state if it has no checks. If all of its contexts are given, it is as
    /// the latest run of each check is, and as `checks` say: failing, if anything failed but the
    /// checks which wait on somebody; else waiting, if one of those has not passed; else running,
    /// if a check run has not finished; else not run, if a check required of its branch was not
    /// reported; else waiting, if a status is still to be given, as by somebody approving; else
    /// passing. If they are not all given, it is as the state of them all is.
    fn of(node: &serde_json::Value, checks: &CiChecks) -> Option<Ci> {
        if node.get("mergeable").and_then(|m| m.as_str()) == Some("CONFLICTING") {
            return Some(Ci::Conflicting);
        }
        let rollup = node.pointer("/commits/nodes/0/commit/statusCheckRollup")?;
        let state = rollup.get("state").and_then(|state| state.as_str());
        // All of the contexts, if they are known: none, if there are no checks.
        let all = rollup.pointer("/contexts/pageInfo/hasNextPage").and_then(|more| more.as_bool()) == Some(false);
        let contexts: Option<Vec<Context>> = match rollup {
            serde_json::Value::Null => Some(Vec::new()),
            _ if all => rollup.pointer("/contexts/nodes").and_then(|nodes| nodes.as_array()).map(|nodes| nodes.iter().map(Context::of).collect()),
            _ => None,
        };
        if let Some(contexts) = &contexts {
            let latest: Vec<&Context> = contexts.iter().filter(|context| !contexts.iter().any(|other| context.before(other))).collect();
            let is_waiting = |context: &&Context| context.name.is_some_and(|name| checks.waiting.iter().any(|check| check == name));
            let base = node.get("baseRefName").and_then(|base| base.as_str());
            let mut required = checks.required.iter().filter(|(branch, _)| Some(branch.as_str()) == base).map(|(_, check)| check);
            let unreported = required.any(|check| !latest.iter().any(|context| context.name == Some(check.as_str())));
            return if latest.iter().any(|context| context.failed && !is_waiting(context)) {
                Some(Ci::Failing)
            } else if latest.iter().any(|context| is_waiting(context) && (context.failed || !context.finished)) {
                Some(Ci::Waiting)
            } else if latest.iter().any(|context| context.run && !context.finished) {
                Some(Ci::Running)
            } else if unreported {
                Some(Ci::NotRun)
            } else if latest.iter().any(|context| !context.finished) {
                Some(Ci::Waiting)
            } else if latest.is_empty() {
                None
            } else {
                Some(Ci::Passing)
            };
        }
        match state? {
            "FAILURE" | "ERROR" => Some(Ci::Failing),
            "EXPECTED" => Some(Ci::Waiting),
            "PENDING" => Some(Ci::Running),
            "SUCCESS" => Some(Ci::Passing),
            _ => None,
        }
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
/// and, if it is asked, as it need not be, `mergeable baseRefName commits(last: 1) { nodes { commit { statusCheckRollup { state
/// contexts(first: 50) { pageInfo { hasNextPage } nodes { ... on CheckRun { name status conclusion startedAt checkSuite { app { databaseId } workflowRun { workflow { databaseId } } } } ... on StatusContext { context state } } } } } } }`
/// of a repository: a page after another; or none, if nothing was given, as they need not be.
/// GitHub often cannot give all of it, which it says, beside what it can: then what it could not
/// is `warned` of, and of each pull request, only what it gave all of is kept, so of the rest
/// nothing is said, rather than that they have no comments; and if none of it could be given,
/// none are said. Only if what is given is not what it would be is it not read.
pub fn reviews(text: &str, checks: &CiChecks, warned: &mut Vec<String>) -> Result<Option<BTreeMap<u64, Review>>, String> {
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
            if let Some((number, review)) = review(node, checks, errors.is_some()) {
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
fn review(node: &serde_json::Value, checks: &CiChecks, failing: bool) -> Option<(u64, Review)> {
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
    Some((number, Review { comments, decision, approved_by: by("APPROVED"), changes_by: by("CHANGES_REQUESTED"), ci: Ci::of(node, checks) }))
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
        reviews(&text, &CiChecks::default(), &mut warned).unwrap().unwrap();
        assert_eq!(warned, vec!["Not all of the pages of reviews were given, so some pull requests' are not said"]);
        let text = text + &last;
        let mut warned = Vec::new();
        let found = reviews(&text, &CiChecks::default(), &mut warned).unwrap().unwrap();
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
        assert_eq!(reviews(" \n", &CiChecks::default(), &mut warned), Ok(None));
        assert_eq!(warned, vec!["There are no reviews, so none are said"]);
        assert!(reviews("{", &CiChecks::default(), &mut Vec::new()).unwrap_err().starts_with("The reviews are not JSON"));
        assert_eq!(reviews("[]", &CiChecks::default(), &mut Vec::new()).unwrap_err(), "The reviews are not of the pull requests of a repository");
    }

    #[test]
    fn how_ci_is_going_is_kept_if_asked() {
        let node = |mergeable: &str, state: &str| {
            let text = format!(
                r#"{{"number": 1, "mergeable": {mergeable}, "commits": {{"nodes": [{{"commit": {{"statusCheckRollup": {state}}}}}]}},
                    "reviewDecision": null, "comments": {{"totalCount": 0}}, "reviewThreads": {{"totalCount": 0}}, "latestOpinionatedReviews": {{"nodes": []}}}}"#
            );
            let page = format!(r#"{{"data": {{"repository": {{"pullRequests": {{"nodes": [{text}]}}}}}}}}"#);
            reviews(&page, &CiChecks::default(), &mut Vec::new()).unwrap().unwrap()[&1].ci
        };
        let state = |state: &str| format!(r#"{{"state": "{state}"}}"#);
        // That it conflicts, whatever its checks are, as it cannot be merged as it is.
        assert_eq!(node(r#""CONFLICTING""#, &state("SUCCESS")), Some(Ci::Conflicting));
        assert_eq!(node(r#""CONFLICTING""#, "null"), Some(Ci::Conflicting));
        // Else how its checks are, all at once, whether or not it is known if it conflicts.
        for (rollup, ci) in [("FAILURE", Ci::Failing), ("ERROR", Ci::Failing), ("PENDING", Ci::Running), ("EXPECTED", Ci::Waiting), ("SUCCESS", Ci::Passing)] {
            assert_eq!(node(r#""MERGEABLE""#, &state(rollup)), Some(ci), "{rollup}");
            assert_eq!(node(r#""UNKNOWN""#, &state(rollup)), Some(ci), "{rollup}");
        }
        // Nothing, if it has no checks, or they are what is not known.
        assert_eq!(node(r#""MERGEABLE""#, "null"), None);
        assert_eq!(node(r#""MERGEABLE""#, &state("NEW")), None);
        // Nor if it was not asked, as it need not be.
        let page = r#"{"data": {"repository": {"pullRequests": {"nodes": [{"number": 1, "reviewDecision": null, "comments": {"totalCount": 0},
            "reviewThreads": {"totalCount": 0}, "latestOpinionatedReviews": {"nodes": []}}]}}}}"#;
        assert_eq!(reviews(page, &CiChecks::default(), &mut Vec::new()).unwrap().unwrap()[&1].ci, None);
        assert_eq!(serde_json::to_string(&Ci::Conflicting).unwrap(), "\"conflicting\"");
        // What failed only of the checks which wait on somebody is waiting, if all of them are known.
        let of = |_: &str, rollup: &str, checks: &CiChecks| {
            let text = format!(
                r#"{{"data": {{"repository": {{"pullRequests": {{"nodes": [{{"number": 1, "mergeable": "UNKNOWN", "baseRefName": "main",
                    "commits": {{"nodes": [{{"commit": {{"statusCheckRollup": {rollup}}}}}]}},
                    "reviewDecision": null, "comments": {{"totalCount": 0}}, "reviewThreads": {{"totalCount": 0}}, "latestOpinionatedReviews": {{"nodes": []}}}}]}}}}}}}}"#
            );
            reviews(&text, checks, &mut Vec::new()).unwrap().unwrap()[&1].ci
        };
        let rollup = |state: &str, contexts: &str, more: bool| {
            format!(r#"{{"state": "{state}", "contexts": {{"pageInfo": {{"hasNextPage": {more}}}, "nodes": [{contexts}]}}}}"#)
        };
        let waiting = CiChecks { waiting: vec!["authorize".into()], ..CiChecks::default() };
        let checked = |contexts: &str, more: bool| {
            let rollup = rollup("FAILURE", contexts, more);
            (of("", &rollup, &waiting), of("", &rollup, &CiChecks::default()))
        };
        let authorize = r#"{"name": "authorize", "conclusion": "FAILURE"}, {"name": "build", "conclusion": "SUCCESS"}, {"name": "test", "conclusion": null}"#;
        assert_eq!(checked(authorize, false), (Some(Ci::Waiting), Some(Ci::Failing)));
        // Not if anything else failed, of runs or statuses, or was cancelled, or it is not known.
        for other in [r#"{"name": "build", "conclusion": "FAILURE"}"#, r#"{"name": "test", "conclusion": "CANCELLED"}"#, r#"{"context": "ci/x", "state": "ERROR"}"#] {
            assert_eq!(checked(&format!("{authorize}, {other}"), false).0, Some(Ci::Failing), "{other}");
        }
        assert_eq!(checked(authorize, true).0, Some(Ci::Failing));
        // As all of them are known, it is as they are, not as the state of them all is.
        assert_eq!(checked(r#"{"name": "build", "conclusion": "SUCCESS"}"#, false).0, Some(Ci::Passing));
        assert_eq!(checked(r#"{"context": "authorize", "state": "FAILURE"}"#, false).0, Some(Ci::Waiting));
        // As it is while one of them has not finished, as when it waits to be approved.
        let held = r#"{"name": "authorize", "status": "WAITING", "conclusion": null}, {"name": "DCO", "status": "COMPLETED", "conclusion": "SUCCESS"}"#;
        assert_eq!(of("", &rollup("PENDING", held, false), &waiting), Some(Ci::Waiting));
        assert_eq!(of("", &rollup("PENDING", held, false), &CiChecks::default()), Some(Ci::Running));
        // And it is not run, to be run again, if any check required of its branch has not been
        // reported, though all that has passed, and nothing is running; but not of one required
        // of another branch.
        let ran = r#"{"name": "authorize", "status": "COMPLETED", "conclusion": "SUCCESS"}, {"name": "Envoy/Checks", "status": "COMPLETED", "conclusion": "SUCCESS"}"#;
        let required = |checks: &[(&str, &str)]| CiChecks {
            required: checks.iter().map(|(branch, check)| (branch.to_string(), check.to_string())).collect(),
            ..waiting.clone()
        };
        assert_eq!(of("", &rollup("SUCCESS", ran, false), &required(&[("main", "Envoy/Checks")])), Some(Ci::Passing));
        assert_eq!(of("", &rollup("SUCCESS", ran, false), &required(&[("main", "Envoy/Checks"), ("main", "Envoy/macOS")])), Some(Ci::NotRun));
        let going = format!(r#"{ran}, {{"name": "request", "status": "IN_PROGRESS", "conclusion": null}}"#);
        assert_eq!(of("", &rollup("PENDING", &going, false), &required(&[("main", "Envoy/macOS")])), Some(Ci::Running));
        assert_eq!(of("", &rollup("SUCCESS", ran, false), &required(&[("release/v1.38", "Envoy/macOS")])), Some(Ci::Passing));
        assert_eq!(of("", "null", &required(&[("main", "Envoy/Checks")])), Some(Ci::NotRun));
        // Unless not all of its checks are known, when it is as they all are.
        assert_eq!(of("", &rollup("SUCCESS", ran, true), &required(&[("main", "Envoy/macOS")])), Some(Ci::Passing));
        // Only the latest run of a check counts: one run again is as it ran again, and one queued
        // again has not finished.
        let again = |old: &str, new: &str, started: &str| {
            format!(r#"{{"name": "authorize", "status": "COMPLETED", "conclusion": "{old}", "startedAt": "2026-12-01T00:00:00Z"}},
                       {{"name": "authorize", "status": "{new}", "conclusion": {}, "startedAt": {started}}},
                       {{"name": "Envoy/Checks", "status": "COMPLETED", "conclusion": "SUCCESS"}}"#,
                if new == "COMPLETED" { r#""SUCCESS""# } else { "null" })
        };
        let main = required(&[("main", "Envoy/Checks")]);
        assert_eq!(of("", &rollup("FAILURE", &again("CANCELLED", "COMPLETED", r#""2026-12-02T00:00:00Z""#), false), &main), Some(Ci::Passing));
        assert_eq!(of("", &rollup("PENDING", &again("SUCCESS", "QUEUED", "null"), false), &main), Some(Ci::Waiting));
        // But not of others of the same name made by another workflow, or ones before it.
        let workflow = |id: u32, conclusion: &str, started: &str| {
            format!(r#"{{"name": "request", "status": "COMPLETED", "conclusion": "{conclusion}", "startedAt": "{started}",
                        "checkSuite": {{"app": {{"databaseId": 15368}}, "workflowRun": {{"workflow": {{"databaseId": {id}}}}}}}}}"#)
        };
        let two = format!("{}, {}, {ran}", workflow(1, "FAILURE", "2026-11-05T00:00:00Z"), workflow(2, "SKIPPED", "2026-12-05T00:00:00Z"));
        assert_eq!(of("", &rollup("FAILURE", &two, false), &main), Some(Ci::Failing));
        let one = format!("{}, {}, {ran}", workflow(1, "FAILURE", "2026-11-05T00:00:00Z"), workflow(1, "SUCCESS", "2026-12-05T00:00:00Z"));
        assert_eq!(of("", &rollup("FAILURE", &one, false), &main), Some(Ci::Passing));
        // As are those of an app, not of a workflow, of the same app, but not of another.
        let app = |id: u32, conclusion: &str, started: &str| {
            format!(r#"{{"name": "Envoy/Checks", "status": "COMPLETED", "conclusion": "{conclusion}", "startedAt": "{started}",
                        "checkSuite": {{"app": {{"databaseId": {id}}}, "workflowRun": null}}}}"#)
        };
        let rerun = format!("{}, {}", app(1, "FAILURE", "2026-11-05T00:00:00Z"), app(1, "SUCCESS", "2026-12-05T00:00:00Z"));
        assert_eq!(of("", &rollup("FAILURE", &rerun, false), &main), Some(Ci::Passing));
        let other = format!("{}, {}", app(1, "FAILURE", "2026-11-05T00:00:00Z"), app(2, "SUCCESS", "2026-12-05T00:00:00Z"));
        assert_eq!(of("", &rollup("FAILURE", &other, false), &main), Some(Ci::Failing));
        assert_eq!(of("", &rollup("FAILURE", &again("CANCELLED", "COMPLETED", r#""2026-11-30T00:00:00Z""#), false), &main), Some(Ci::Waiting));
        // A status still to be given, as by somebody approving, is not running: so what has not
        // run is said before it, and else it is waiting.
        let shepherd = format!(r#"{ran}, {{"context": "api-shepherds must approve", "state": "PENDING"}}"#);
        assert_eq!(of("", &rollup("PENDING", &shepherd, false), &required(&[("main", "Envoy/macOS")])), Some(Ci::NotRun));
        assert_eq!(of("", &rollup("PENDING", &shepherd, false), &main), Some(Ci::Waiting));
        // A check run which has a conclusion but has not completed, as when it is run again, has
        // not finished.
        let rerun = r#"{"name": "Envoy/Checks", "status": "IN_PROGRESS", "conclusion": "SUCCESS"}"#;
        assert_eq!(of("", &rollup("PENDING", rerun, false), &main), Some(Ci::Running));
        // What failed is said before what has not run.
        let failed = r#"{"name": "Envoy/Checks", "status": "COMPLETED", "conclusion": "FAILURE"}"#;
        assert_eq!(of("", &rollup("FAILURE", failed, false), &required(&[("main", "Envoy/macOS")])), Some(Ci::Failing));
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
        let found = reviews(failed, &CiChecks::default(), &mut warned).unwrap().unwrap();
        assert_eq!(found.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert_eq!(warned[0], "Some of the reviews could not be fetched: Something went wrong");
        assert_eq!(warned.len(), 5);
        // As are pages of which nothing could be given, beside those of which something could.
        let nothing = r#"{"errors": [{"message": "Timeout"}], "data": null}"#;
        let mut warned = Vec::new();
        assert_eq!(reviews(&format!("{failed}{nothing}"), &CiChecks::default(), &mut warned).unwrap().unwrap(), found);
        assert_eq!(warned.last().map(String::as_str), Some("Some of the reviews could not be fetched: Timeout"));
        // And if none could be, none are said, as if none were given, which is warned of.
        let mut warned = Vec::new();
        assert_eq!(reviews(nothing, &CiChecks::default(), &mut warned), Ok(None));
        assert_eq!(warned, vec!["Some of the reviews could not be fetched: Timeout", "None of the reviews could be fetched, so none are said"]);
        // As is what GitHub says in place of a page, beside those it gave.
        let refused = r#"{"message": "API rate limit exceeded", "documentation_url": "https://docs.github.com"}"#;
        let mut warned = Vec::new();
        assert_eq!(reviews(&format!("{failed}{refused}"), &CiChecks::default(), &mut warned).unwrap().unwrap(), found);
        assert_eq!(warned.last().map(String::as_str), Some("Some of the reviews could not be fetched: API rate limit exceeded"));
        let mut warned = Vec::new();
        assert_eq!(reviews(r#"{"message": "Bad credentials"}"#, &CiChecks::default(), &mut warned), Ok(None));
        assert_eq!(warned, vec!["Some of the reviews could not be fetched: Bad credentials", "None of the reviews could be fetched, so none are said"]);
        // And that not all who reviewed one were fetched.
        let more = failed.replacen(r#""latestOpinionatedReviews": {"nodes": []}"#, r#""latestOpinionatedReviews": {"pageInfo": {"hasNextPage": true}, "nodes": []}"#, 1);
        let mut warned = Vec::new();
        reviews(&more, &CiChecks::default(), &mut warned).unwrap();
        assert!(warned.contains(&"Not all of the reviews of #1 were fetched, so not all who reviewed it are said".to_string()), "{warned:?}");
        // Nor is anything warned of if there were no errors.
        let mut warned = Vec::new();
        let none = failed.replacen(r#""errors": [{"message": "Something went wrong"}]"#, r#""errors": []"#, 1);
        assert_eq!(reviews(&none, &CiChecks::default(), &mut warned).unwrap().unwrap().keys().copied().collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(warned.len(), 3, "{warned:?}");
    }
}
