//! How the review of each open pull request is going, as GitHub's GraphQL API gives it: how much
//! has been said of it, and whether it is approved. Only that is kept, and who approved it, or
//! asked for changes, by their logins.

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

/// How the review of a pull request is going.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Review {
    /// How many comments, and threads of review, there are of it.
    pub comments: u32,
    pub decision: Option<Decision>,
    pub approved_by: Vec<String>,
    pub changes_by: Vec<String>,
}

/// The reviews of the pull requests, by their numbers, from what `gh api graphql --paginate`
/// gives of `pullRequests { nodes { number reviewDecision comments { totalCount }
/// reviewThreads { totalCount } latestOpinionatedReviews { pageInfo { hasNextPage } nodes { state author { login } } } } }`
/// of a repository: a page after another; or none, if nothing was given, as they need not be.
/// GitHub often cannot give all of it, which it says, beside what it can: then what it could not
/// is `warned` of, and of each pull request, only what it gave all of is kept, so of the rest
/// nothing is said, rather than that they have no comments; and if none of it could be given,
/// none are said. Only if what is given is not what it would be is it not read.
pub fn reviews(text: &str, warned: &mut Vec<String>) -> Result<Option<BTreeMap<u64, Review>>, String> {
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
            if let Some((number, review)) = review(node, errors.is_some()) {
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
fn review(node: &serde_json::Value, failing: bool) -> Option<(u64, Review)> {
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
    Some((number, Review { comments, decision, approved_by: by("APPROVED"), changes_by: by("CHANGES_REQUESTED") }))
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
        reviews(&text, &mut warned).unwrap().unwrap();
        assert_eq!(warned, vec!["Not all of the pages of reviews were given, so some pull requests' are not said"]);
        let text = text + &last;
        let mut warned = Vec::new();
        let found = reviews(&text, &mut warned).unwrap().unwrap();
        assert_eq!(
            found[&1],
            Review { comments: 5, decision: Some(Decision::Approved), approved_by: vec!["ann".into()], changes_by: vec!["bob".into()] }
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
        assert_eq!(reviews(" \n", &mut warned), Ok(None));
        assert_eq!(warned, vec!["There are no reviews, so none are said"]);
        assert!(reviews("{", &mut Vec::new()).unwrap_err().starts_with("The reviews are not JSON"));
        assert_eq!(reviews("[]", &mut Vec::new()).unwrap_err(), "The reviews are not of the pull requests of a repository");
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
        let found = reviews(failed, &mut warned).unwrap().unwrap();
        assert_eq!(found.keys().copied().collect::<Vec<_>>(), vec![1]);
        assert_eq!(warned[0], "Some of the reviews could not be fetched: Something went wrong");
        assert_eq!(warned.len(), 5);
        // As are pages of which nothing could be given, beside those of which something could.
        let nothing = r#"{"errors": [{"message": "Timeout"}], "data": null}"#;
        let mut warned = Vec::new();
        assert_eq!(reviews(&format!("{failed}{nothing}"), &mut warned).unwrap().unwrap(), found);
        assert_eq!(warned.last().map(String::as_str), Some("Some of the reviews could not be fetched: Timeout"));
        // And if none could be, none are said, as if none were given, which is warned of.
        let mut warned = Vec::new();
        assert_eq!(reviews(nothing, &mut warned), Ok(None));
        assert_eq!(warned, vec!["Some of the reviews could not be fetched: Timeout", "None of the reviews could be fetched, so none are said"]);
        // As is what GitHub says in place of a page, beside those it gave.
        let refused = r#"{"message": "API rate limit exceeded", "documentation_url": "https://docs.github.com"}"#;
        let mut warned = Vec::new();
        assert_eq!(reviews(&format!("{failed}{refused}"), &mut warned).unwrap().unwrap(), found);
        assert_eq!(warned.last().map(String::as_str), Some("Some of the reviews could not be fetched: API rate limit exceeded"));
        let mut warned = Vec::new();
        assert_eq!(reviews(r#"{"message": "Bad credentials"}"#, &mut warned), Ok(None));
        assert_eq!(warned, vec!["Some of the reviews could not be fetched: Bad credentials", "None of the reviews could be fetched, so none are said"]);
        // And that not all who reviewed one were fetched.
        let more = failed.replacen(r#""latestOpinionatedReviews": {"nodes": []}"#, r#""latestOpinionatedReviews": {"pageInfo": {"hasNextPage": true}, "nodes": []}"#, 1);
        let mut warned = Vec::new();
        reviews(&more, &mut warned).unwrap();
        assert!(warned.contains(&"Not all of the reviews of #1 were fetched, so not all who reviewed it are said".to_string()), "{warned:?}");
        // Nor is anything warned of if there were no errors.
        let mut warned = Vec::new();
        let none = failed.replacen(r#""errors": [{"message": "Something went wrong"}]"#, r#""errors": []"#, 1);
        assert_eq!(reviews(&none, &mut warned).unwrap().unwrap().keys().copied().collect::<Vec<_>>(), vec![1, 2]);
        assert_eq!(warned.len(), 3, "{warned:?}");
    }
}
