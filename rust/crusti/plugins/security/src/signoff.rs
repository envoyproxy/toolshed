//! Sign-off of advisories with the site's labels (`crusti_sdk::labels`). A sign-off records that
//! someone checked part of an advisory, beyond it existing and being well formed. The releases
//! config sets which labels sign off which check (`releases::Column::signed`).

use super::{ADVISORY, Check};
use crate::releases::Releases;
use crusti_sdk::labels::{Given, Labels};

/// The column name for a check of an advisory.
pub fn key(check: Check) -> String {
    check.name().to_ascii_lowercase()
}

/// The labels that sign off a check. Empty if the check takes no sign-off.
pub fn labels_of(releases: &Releases, check: Check) -> Vec<String> {
    releases.column(&key(check)).map(|column| column.signed).unwrap_or_default()
}

/// The label that signs off a check of an advisory, if any.
pub fn signed<'a>(labels: Option<&'a Labels>, id: &str, wanted: &[String]) -> Option<&'a Given> {
    labels?.of(ADVISORY, id).into_iter().find(|given| wanted.contains(&given.label))
}

/// The override label on an advisory, if it has one: it passes every check of the advisory.
/// Whether one that is not accepted yet is ready does not depend on it (`verdict::complete`).
pub fn overridden<'a>(releases: &Releases, labels: Option<&'a Labels>, id: &str) -> Option<&'a Given> {
    signed(labels, id, &releases.overrides)
}

/// The label on an advisory, if it has one, that says a review found issues in its fix.
pub fn review_issues<'a>(releases: &Releases, labels: Option<&'a Labels>, id: &str) -> Option<&'a Given> {
    signed(labels, id, &releases.review_issues)
}

/// The hover text: who signed it off, and when.
pub fn said(given: &Given) -> String {
    let by = given.by.as_deref().map(|by| format!(" by {by}")).unwrap_or_default();
    let at = given.at.as_deref().map(|at| format!(" on {at}")).unwrap_or_default();
    format!("Signed off ({}){by}{at}", given.label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crusti_sdk::labels::Label;

    #[test]
    fn credits_some_have_accepted_are_under_way() {
        let credit = |state: &str| crate::Credit { login: "someone".into(), kind: "reporter".into(), state: state.into() };
        let advisory = |states: &[&str]| crate::Advisory { credits: states.iter().map(|state| credit(state)).collect(), ..crate::Advisory::default() };
        let is = |states: &[&str]| (advisory(states).done(Check::Credits), advisory(states).partly(Check::Credits));
        assert_eq!([is(&["accepted"]), is(&["accepted", "pending"]), is(&["pending"]), is(&[])], [(true, false), (false, true), (false, false), (true, false)]);
    }

    #[test]
    fn a_check_is_signed_off_by_any_label_written_for_it() {
        let label = |name: &str| Label { name: name.into(), on: vec![ADVISORY.into()], ..Label::default() };
        let given = |id: &str, name: &str| Given { kind: ADVISORY.into(), id: id.into(), label: name.into(), by: Some("someone".into()), at: None };
        let labels = Labels {
            labels: vec![label("review:all"), label("review:score")],
            given: vec![given("GHSA-a", "review:score"), given("GHSA-b", "review:all")],
            ..Labels::default()
        };
        let labels = Labels::checked(labels, "2099-01-01T00:00:00Z").unwrap();
        let score = ["review:score".to_string(), "review:all".to_string()];
        let is = |id: &str, wanted: &[String]| signed(Some(&labels), id, wanted).map(|given| given.label.clone());
        assert_eq!((is("GHSA-a", &score), is("GHSA-b", &score), is("GHSA-c", &score), is("GHSA-a", &[])), (Some("review:score".into()), Some("review:all".into()), None, None));
        assert_eq!(said(signed(Some(&labels), "GHSA-a", &score).unwrap()), "Signed off (review:score) by someone");
    }
}
