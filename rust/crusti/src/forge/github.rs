//! GitHub, as a forge: where what is on it is, who is who on it, and its mark.

use super::{Forge, Words};

pub struct GitHub;

const GITHUB: &str = "https://github.com/";

impl Forge for GitHub {
    fn name(&self) -> &'static str {
        "GitHub"
    }

    /// From its Octicons: Copyright (c) GitHub Inc., MIT licensed. As GitHub's logo guidelines
    /// have it, it is only used to link to GitHub.
    fn mark(&self) -> &'static str {
        r#"<svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true"><path fill="currentColor" d="M8 0c4.42 0 8 3.58 8 8a8.013 8.013 0 0 1-5.45 7.59c-.4.08-.55-.17-.55-.38 0-.27.01-1.13.01-2.2 0-.75-.25-1.23-.54-1.48 1.78-.2 3.65-.88 3.65-3.95 0-.88-.31-1.59-.82-2.15.08-.2.36-1.02-.08-2.12 0 0-.67-.22-2.2.82-.64-.18-1.32-.27-2-.27-.68 0-1.36.09-2 .27-1.53-1.03-2.2-.82-2.2-.82-.44 1.1-.16 1.92-.08 2.12-.51.56-.82 1.28-.82 2.15 0 3.06 1.86 3.75 3.64 3.95-.23.2-.44.55-.51 1.07-.46.21-1.61.55-2.33-.66-.15-.24-.6-.83-1.23-.82-.67.01-.27.38.01.53.34.19.73.9.82 1.13.16.45.68 1.31 2.69.94 0 .67.01 1.3.01 1.49 0 .21-.15.45-.55.38A7.995 7.995 0 0 1 0 8c0-4.42 3.58-8 8-8Z"/></svg>"#
    }

    fn words(&self) -> Words {
        Words { workflow: "workflow", run: "run" }
    }

    fn commit(&self, repo: &str, sha: &str) -> String {
        format!("{GITHUB}{repo}/commit/{sha}")
    }

    fn checks(&self, repo: &str, sha: &str) -> String {
        format!("{GITHUB}{repo}/commit/{sha}/checks")
    }

    fn run(&self, repo: &str, id: &str) -> String {
        format!("{GITHUB}{repo}/actions/runs/{id}")
    }

    /// An app, which is named `<name>[bot]` where it is the author of something, is where
    /// apps are.
    fn person(&self, login: &str) -> String {
        match login.strip_suffix("[bot]") {
            Some(app) if !app.is_empty() => format!("{GITHUB}apps/{app}"),
            _ => format!("{GITHUB}{login}"),
        }
    }

    fn avatar(&self, login: &str) -> Option<String> {
        let named = !login.is_empty() && login.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        named.then(|| format!("{GITHUB}{login}.png?size=48"))
    }

    fn link<'a>(&self, url: &'a str) -> Option<&'a str> {
        url.strip_prefix(GITHUB).filter(|rest| !rest.is_empty()).map(|_| url)
    }

    /// By the owner and the name which the link starts with, whatever they are, and not by
    /// where `actions` is first in it, as either may be that.
    fn commit_of_run(&self, run: &str, sha: &str) -> Option<String> {
        let mut parts = self.link(run)?.strip_prefix(GITHUB)?.split('/');
        let (owner, name) = (parts.next().filter(|part| !part.is_empty())?, parts.next().filter(|part| !part.is_empty())?);
        (parts.next() == Some("actions")).then(|| self.commit(&format!("{owner}/{name}"), sha))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn people_are_as_github_has_them() {
        assert_eq!(GitHub.person("some-one"), "https://github.com/some-one");
        assert_eq!(GitHub.person("dependabot[bot]"), "https://github.com/apps/dependabot");
        assert_eq!(GitHub.person("[bot]"), "https://github.com/[bot]");
        assert_eq!(GitHub.avatar("some-one").unwrap(), "https://github.com/some-one.png?size=48");
        // Not of what could not be a login, as it would be asked for of whatever that is.
        for login in ["", "a b", "a/b", "a?b", "../x", "dependabot[bot]"] {
            assert_eq!(GitHub.avatar(login), None, "{login}");
        }
    }

    #[test]
    fn only_links_to_github_are_followed() {
        assert_eq!(GitHub.link("https://github.com/envoyproxy/envoy/actions/runs/1"), Some("https://github.com/envoyproxy/envoy/actions/runs/1"));
        assert_eq!(GitHub.link("javascript:alert(1)//x/actions/1"), None);
        assert_eq!(GitHub.link("https://github.com.evil/x"), None);
        assert_eq!(GitHub.link("https://github.com/"), None);
        assert_eq!(GitHub.link(""), None);
    }

    #[test]
    fn a_run_says_where_its_commit_is() {
        let run = "https://github.com/envoyproxy/envoy/actions/runs/2";
        assert_eq!(GitHub.commit_of_run(run, "abcdef0").unwrap(), "https://github.com/envoyproxy/envoy/commit/abcdef0");
        assert_eq!(GitHub.commit_of_run("https://github.com/envoyproxy/envoy/pull/1", "abc"), None);
        // Whatever the repository is called.
        let commit = |run: &str| GitHub.commit_of_run(run, "abc");
        assert_eq!(commit("https://github.com/actions/runner/actions/runs/1").unwrap(), "https://github.com/actions/runner/commit/abc");
        assert_eq!(commit("https://github.com/owner/actions/actions/runs/1").unwrap(), "https://github.com/owner/actions/commit/abc");
        assert_eq!(commit("https://github.com/actions/runs/1"), None);
        assert_eq!(commit("https://github.com//envoy/actions/runs/1"), None);
        assert_eq!(GitHub.commit_of_run("https://elsewhere.example/x/actions/runs/2", "abc"), None);
    }
}
