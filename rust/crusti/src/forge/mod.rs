//! The forge, which is where the repository is, with its commits, what runs on them, and the
//! people: GitHub, or another. The site links to it, and shows who is who as it has them, and
//! only it knows how: none of CI's pages makes a link to it, or says what it is called.
//!
//! There is one, of a site. Which is chosen here, as `forge`, and nowhere else. Each that there
//! could be is a file of its own beside this: `github` is the one there is.
//!
//! What is on-call's is not through this yet: its links to pull requests, issues and the runs
//! to approve, and what it says of them, are GitHub's, as what it reads is. That is its own to
//! be, as what is added to the site may be of one forge, where CI's pages may not.

/// What a forge says of itself, and the links to what is on it.
pub trait Forge: Sync {
    /// What it is called.
    fn name(&self) -> &'static str;

    /// Its mark, as an SVG, to go before a link to it.
    fn mark(&self) -> &'static str;

    /// What it calls what runs on a commit, and one time that it did.
    fn words(&self) -> Words;

    /// A commit of a repository, which is named as the reports name it.
    fn commit(&self, repo: &str, sha: &str) -> String;

    /// All that ran on a commit, which is where its runs are if which they were is not known.
    fn checks(&self, repo: &str, sha: &str) -> String;

    /// A run, by its id.
    fn run(&self, repo: &str, id: &str) -> String;

    /// Someone, by their login.
    fn person(&self, login: &str) -> String;

    /// Someone's picture, if their login could be one, as it is asked for by nothing else.
    fn avatar(&self, login: &str) -> Option<String>;

    /// A link, if it is to the forge, as links from the data are only followed there.
    fn link<'a>(&self, url: &'a str) -> Option<&'a str>;

    /// The commit which a run was of, from the link to the run, if that is to the forge, as
    /// `link` has it, and says where it is.
    fn commit_of_run(&self, run: &str, sha: &str) -> Option<String>;
}

/// What a forge calls things.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Words {
    /// What runs on a commit: a workflow, or a pipeline.
    pub workflow: &'static str,
    /// One time that it did.
    pub run: &'static str,
}

mod github;

pub use github::GitHub;

/// The forge of this site.
pub fn forge() -> &'static dyn Forge {
    &GitHub
}

/// A repository on the forge, as links to what is in it.
#[derive(Clone, Debug, PartialEq)]
pub struct Links(String);

impl Links {
    /// Of a repository, as the reports name it, which is for the forge to read.
    pub fn new(repo: &str) -> Links {
        Links(repo.to_string())
    }

    pub fn commit(&self, sha: &str) -> String {
        forge().commit(&self.0, sha)
    }

    /// The checks of a commit, which is where its runs are if which they were is not known.
    pub fn checks(&self, sha: &str) -> String {
        forge().checks(&self.0, sha)
    }

    /// A run, if its id is known, as some in the reports are not.
    pub fn run(&self, id: &str) -> Option<String> {
        (!id.is_empty()).then(|| forge().run(&self.0, id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_to_github() {
        let links = Links::new("envoyproxy/envoy");
        assert_eq!(links.commit("abc"), "https://github.com/envoyproxy/envoy/commit/abc");
        assert_eq!(links.checks("abc"), "https://github.com/envoyproxy/envoy/commit/abc/checks");
        assert_eq!(links.run("1").unwrap(), "https://github.com/envoyproxy/envoy/actions/runs/1");
        assert_eq!(links.run(""), None);
    }
}
