//! The patches on each branch the releases are made from, as `git format-patch` writes them.
//! The site reads from them whether each commit names the advisory that it fixes, and describes
//! its change, without running git.
//!
//! Each patch branch sits on its upstream, whose tip is one commit on top of a public commit: the
//! base. The patches are the branch's commits after the upstream. Whoever gets them has only
//! what is public, so each line is checked as they would use it: the base must be on a branch of
//! the public remote, and `git am` (`patchset::APPLY`), run there, must give the branch's files.
//!
//! gix finds the commits. `git format-patch` writes their text, because only it handles every
//! change `git am` accepts: binary files, renames, mode changes and the rest. Git runs in a
//! scratch repository that borrows the clone's objects, with no configuration, hooks, notes or
//! attributes but those in the branches' own files, so the result does not depend on whose
//! clone it is, and nothing in the clone changes.

use crate::patchset::{applying, version};
use crate::releases::Releases;
use std::path::{Path, PathBuf};
use std::process::Command;

pub use crate::patchset::{Line, Patch, Patches, SCHEMA};

/// A directory that only this user can read, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Scratch, String> {
        use std::hash::{BuildHasher, Hasher};
        use std::os::unix::fs::DirBuilderExt;
        // The hasher is seeded at random. Making the directory fails if there is one already.
        let name = format!("security-patches-{:016x}", std::collections::hash_map::RandomState::new().build_hasher().finish());
        let dir = std::env::temp_dir().join(name);
        std::fs::DirBuilder::new().mode(0o700).create(&dir).map_err(|problem| format!("cannot make a temporary directory: {problem}"))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A repository of its own in a scratch directory, with the clone's objects and nothing else of
/// it: no branches, notes, configuration or hooks.
struct Workshop {
    scratch: Scratch,
}

impl Workshop {
    fn new(clone: &gix::Repository) -> Result<Workshop, String> {
        let workshop = Workshop { scratch: Scratch::new()? };
        std::fs::create_dir(workshop.repo()).map_err(|problem| problem.to_string())?;
        workshop.git(&["init", "--quiet", "--template="])?;
        let git = workshop.repo().join(".git");
        let of = std::fs::canonicalize(clone.common_dir()).map_err(|problem| problem.to_string())?;
        std::fs::create_dir_all(git.join("objects/info")).map_err(|problem| problem.to_string())?;
        std::fs::write(git.join("objects/info/alternates"), format!("{}\n", of.join("objects").display())).map_err(|problem| problem.to_string())?;
        // A clone with part of the history says where it stops.
        if of.join("shallow").exists() {
            std::fs::copy(of.join("shallow"), git.join("shallow")).map_err(|problem| problem.to_string())?;
        }
        Ok(workshop)
    }

    fn repo(&self) -> PathBuf {
        self.scratch.0.join("repo")
    }

    /// Runs a command in the repository, with none of the user's git configuration or
    /// environment, and returns what it writes.
    fn run(&self, program: &str, args: &[&str]) -> Result<String, String> {
        let mut command = Command::new(program);
        command.args(args).current_dir(self.repo()).stdin(std::process::Stdio::null());
        for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        command.env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null").env("GIT_ATTR_NOSYSTEM", "1").env("GIT_TERMINAL_PROMPT", "0");
        command.env("HOME", &self.scratch.0).env("XDG_CONFIG_HOME", &self.scratch.0).env("LC_ALL", "C");
        for who in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{who}_NAME"), "security").env(format!("GIT_{who}_EMAIL"), "security@localhost");
        }
        let out = command.output().map_err(|problem| format!("cannot run {program}: {problem}"))?;
        if !out.status.success() {
            return Err(crate::plain(Some(&String::from_utf8_lossy(&out.stderr)), 300));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        self.run("git", args)
    }

    /// Runs `git format-patch` on the commits after `on` up to `tip`, and reads the patches back.
    fn format_patch(&self, on: &str, tip: &str) -> Result<Vec<Patch>, String> {
        let out = self.scratch.0.join("out");
        let (to, commits) = (out.display().to_string(), format!("{on}..{tip}"));
        self.git(&["-c", "core.quotepath=off", "format-patch", "--quiet", "--no-color", "--no-notes", "--no-base", "--no-signature", "--no-attach", "-o", &to, &commits])
            .map_err(|problem| format!("git format-patch failed: {problem}"))?;
        let mut names: Vec<_> = std::fs::read_dir(&out).map_err(|problem| problem.to_string())?.filter_map(|entry| entry.ok()?.file_name().into_string().ok()).collect();
        names.sort();
        names
            .into_iter()
            .map(|name| {
                let text = std::fs::read(out.join(&name)).map_err(|problem| problem.to_string())?;
                let text = String::from_utf8(text).map_err(|_| format!("{name} is not UTF-8 text"))?;
                Ok(Patch { name, text })
            })
            .collect()
    }

    /// Checks the patches as whoever gets them uses them: with the base checked out, and the
    /// patches in a directory of their own, `patchset::APPLY` must apply them all. Then the
    /// upstream's own commit, which no patch has, is added, and the files must be the branch's,
    /// to the byte.
    fn applies(&self, line: &str, (base, on, tip): (&str, &str, &str), patches: &[Patch]) -> Result<(), String> {
        let short = &base[..12];
        self.git(&["checkout", "--quiet", "--force", "--detach", base]).map_err(|problem| format!("{short} cannot be checked out (a clone without all of its files, as `--filter` makes, cannot be used): {problem}"))?;
        let (dir, version) = ("security-patch-set", version(line));
        let at = self.repo().join(dir).join(&version);
        std::fs::create_dir_all(&at).map_err(|problem| problem.to_string())?;
        for patch in patches {
            std::fs::write(at.join(&patch.name), &patch.text).map_err(|problem| problem.to_string())?;
        }
        let command = applying(dir, &version);
        self.run("sh", &["-c", &command]).map_err(|problem| format!("`{command}` fails on {short}: {problem}"))?;
        std::fs::remove_dir_all(self.repo().join(dir)).map_err(|problem| problem.to_string())?;
        self.git(&["cherry-pick", "--no-commit", on]).map_err(|_| format!("the patches and the upstream's own commit, {}, change the same lines, so what the patches make cannot be compared with the branch", &on[..12]))?;
        if self.git(&["write-tree"])? != self.git(&["rev-parse", &format!("{tip}^{{tree}}")])? {
            return Err(format!("the patches applied on {short} do not give the branch's files"));
        }
        Ok(())
    }
}

/// The branch's tip commit in a clone: the remote-tracking branch first, then the local one.
fn tip(repo: &gix::Repository, branch: &str) -> Option<gix::ObjectId> {
    [format!("refs/remotes/origin/{branch}"), format!("refs/heads/{branch}")]
        .iter()
        .find_map(|name| repo.find_reference(name.as_str()).ok()?.peel_to_commit().ok().map(|commit| commit.id))
}

/// The repositories that a remote of the clone is of, by its URLs as they are configured and as
/// git uses them (`url.<base>.insteadOf`), each as `place` has it.
fn places(repo: &gix::Repository, remote: &str) -> Vec<String> {
    let written = repo.config_snapshot().plumbing().strings(format!("remote.{remote}.url").as_str()).unwrap_or_default();
    let used = repo.find_remote(remote).ok().and_then(|remote| remote.url(gix::remote::Direction::Fetch).map(|url| url.to_bstring()));
    let dir = repo.workdir().unwrap_or_else(|| repo.git_dir());
    written.iter().map(|url| url.to_string()).chain(used.map(|url| url.to_string())).filter(|url| !url.trim().is_empty()).map(|url| place(&url, dir)).collect()
}

/// The repository a URL is of, the same however the URL is written: over https, ssh or git, as
/// `host:path`, with or without a user, a port, `.git` or a slash at its end, in any case. Two
/// that only differ in case are taken to be one. `dir` is where a relative path starts.
fn place(url: &str, dir: &Path) -> String {
    let url = url.trim();
    let (host, path) = match url.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("file") => ("", &rest[rest.find('/').unwrap_or(0)..]),
        Some((_, rest)) => rest.split_once('/').unwrap_or((rest, "")),
        // As git has it, what is before the first `:` is a host if it has no `/`.
        None => url.split_once(':').filter(|(host, _)| !host.contains('/')).unwrap_or(("", url)),
    };
    if host.is_empty() {
        let at = dir.join(path);
        let at = std::fs::canonicalize(&at).or_else(|_| std::fs::canonicalize(format!("{}.git", at.display()))).unwrap_or(at).display().to_string();
        let at = at.trim_end_matches('/');
        return at.strip_suffix("/.git").or_else(|| at.strip_suffix(".git")).unwrap_or(at).to_string();
    }
    let host = host.rsplit('@').next().unwrap_or(host).split(':').next().unwrap_or(host).trim_end_matches('.').to_lowercase();
    // The same forge under another name: github.com is ssh.github.com over port 443.
    let host = ["www.", "ssh.", "altssh."].iter().find_map(|start| host.strip_prefix(start)).unwrap_or(&host);
    let mut parts: Vec<&str> = Vec::new();
    let path = unescaped(path.split(['?', '#']).next().unwrap_or(path));
    for part in path.split('/').filter(|part| !part.is_empty() && *part != ".") {
        if part == ".." {
            parts.pop();
        } else {
            parts.push(part);
        }
    }
    let path = parts.join("/").to_lowercase();
    format!("{host}/{}", path.strip_suffix(".git").unwrap_or(&path).trim_end_matches('/'))
}

/// A path of a URL without its `%` codes.
fn unescaped(path: &str) -> String {
    let (mut bytes, mut rest) = (Vec::new(), path.as_bytes());
    while let Some((first, after)) = rest.split_first() {
        let code = (*first == b'%').then(|| std::str::from_utf8(after.get(..2)?).ok()).flatten().and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(*first));
        rest = if code.is_some() { &after[2..] } else { after };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The branches of the public remote in the clone, each with its tip. Fails if there are none.
fn public_branches(repo: &gix::Repository, remote: &str) -> Result<Vec<(String, gix::ObjectId)>, String> {
    // The releases' own branches are read from `origin`, so it cannot show what is public.
    if remote == "origin" || remote.is_empty() || !remote.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        return Err("the public remote must be one of the clone's, by its name, other than origin".into());
    }
    // Nor can another remote of the same repository, which has the same branches.
    let places = places(repo, remote);
    if places.is_empty() {
        return Err(format!("the public remote {remote} has no URL in the clone's configuration, so it cannot be told from origin"));
    }
    let origin = self::places(repo, "origin");
    if origin.is_empty() {
        return Err(format!("origin has no URL in the clone's configuration, so the public remote {remote} cannot be told from it"));
    }
    if origin.iter().any(|origin| places.contains(origin)) {
        return Err(format!("the public remote {remote} is the same repository as origin"));
    }
    let prefix = format!("refs/remotes/{remote}/");
    let references = repo.references().map_err(|problem| problem.to_string())?;
    let found = references.prefixed(prefix.as_str()).map_err(|problem| problem.to_string())?;
    let branches: Vec<(String, gix::ObjectId)> = found.filter_map(|reference| reference.ok()).filter_map(|mut reference| Some((reference.name().shorten().to_string(), reference.peel_to_commit().ok()?.id))).collect();
    if branches.is_empty() {
        return Err(format!("the clone has no branches of the public remote {remote}: fetch them into {prefix}"));
    }
    Ok(branches)
}

/// The public branch that has a commit, if any does. Looks first at the one whose name ends as
/// the line's does.
fn public_at(repo: &gix::Repository, branches: &[(String, gix::ObjectId)], line: &str, commit: gix::ObjectId) -> Option<String> {
    let mut branches: Vec<_> = branches.iter().collect();
    branches.sort_by_key(|(name, _)| !name.ends_with(line));
    branches.into_iter().find(|(_, tip)| repo.merge_base(*tip, commit).is_ok_and(|base| base.is_some_and(|base| base.detach() == commit))).map(|(name, _)| name.clone())
}

/// Counts the commits after `on` up to `tip`. Fails on a merge, or if `tip` is not on `on`.
fn past(repo: &gix::Repository, on: gix::ObjectId, tip: gix::ObjectId) -> Result<usize, String> {
    let walk = repo.rev_walk([tip]).with_hidden([on]).all().map_err(|problem| problem.to_string())?;
    let mut count = 0;
    for commit in walk {
        let commit = commit.map_err(|problem| problem.to_string())?;
        if commit.parent_ids.len() > 1 {
            return Err(format!("the branch has a merge commit, {}; git am cannot apply merges", commit.id));
        }
        count += 1;
    }
    // The patches must apply on the current upstream, so the branch must contain it.
    let base = repo.merge_base(on, tip).map_err(|problem| problem.to_string())?.map(|id| id.detach());
    if base != Some(on) {
        return Err("the branch is not on the current upstream; rebase it".into());
    }
    Ok(count)
}

/// Whether a patch changes nothing. `git format-patch` writes a commit with no diff as its
/// message alone.
fn is_empty(text: &str) -> bool {
    !text.lines().any(|line| line.starts_with("diff --git "))
}

/// Builds a line's patches from a clone that has its branches, and checks them.
fn line(repo: &gix::Repository, public: Option<&[(String, gix::ObjectId)]>, mut made: Line) -> Line {
    let (Some(on), Some(tip)) = (self::tip(repo, &made.upstream), self::tip(repo, &made.branch)) else {
        made.problem = Some(format!("{} or {} is not in the clone", made.branch, made.upstream));
        return made;
    };
    let base = repo.find_commit(on).ok().and_then(|commit| commit.parent_ids().next().map(|id| id.detach()));
    (made.base, made.on, made.tip) = (base.map(|id| id.to_string()), Some(on.to_string()), Some(tip.to_string()));
    let checked = (|| {
        if past(repo, on, tip)? == 0 {
            return Err("the branch has no patches".into());
        }
        let workshop = Workshop::new(repo)?;
        let (on, tip) = (on.to_string(), tip.to_string());
        made.patches = workshop.format_patch(&on, &tip)?;
        made.empty = made.patches.iter().filter(|patch| is_empty(&patch.text)).map(|patch| patch.name.clone()).collect();
        let base = base.ok_or_else(|| format!("{} has no parent commit to apply the patches on", made.upstream))?;
        let short = base.to_string()[..12].to_string();
        let public = public.ok_or_else(|| format!("{short}, which the patches apply on, is not shown to be public: `--public` was not given"))?;
        made.public = Some(public_at(repo, public, &made.line, base).ok_or_else(|| format!("{short}, which the patches apply on, is on no branch of the public remote"))?);
        if !made.empty.is_empty() {
            return Err(format!("git am stops on a patch that changes nothing: {}", made.empty.join(", ")));
        }
        workshop.applies(&made.line, (&base.to_string(), &on, &tip), &made.patches)
    })();
    made.applies = checked.is_ok();
    made.problem = checked.err();
    made
}

/// The patches for the lines of every unreleased release, from a clone that has their branches.
/// `public` is the clone's remote whose branches are public, which shows that each line's base
/// is. Without it no line is shown to be usable.
pub fn of_clone(releases: &Releases, dir: &Path, public: Option<&str>, now: &str) -> Result<Patches, String> {
    let repo = gix::open(dir).map_err(|problem| format!("{} is not a git clone: {problem}", dir.display()))?;
    let public = public.map(|remote| public_branches(&repo, remote)).transpose()?;
    let mut lines: Vec<Line> = Vec::new();
    for release in releases.releases.iter().filter(|release| release.released.is_none()) {
        let Some(set) = release.set.as_deref().and_then(|name| releases.set(name)).or(releases.sets.first()) else { continue };
        for name in release.lines() {
            if lines.iter().any(|known| known.set == set.name && known.line == name) {
                continue;
            }
            lines.push(line(&repo, public.as_deref(), Line { set: set.name.clone(), line: name.into(), branch: set.branch(name), upstream: set.upstream(name), ..Line::default() }));
        }
    }
    Ok(Patches { schema: SCHEMA, unpublished: true, generated: now.into(), releases: releases.digest(), lines })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::releases::{Release, Set};

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=Someone", "-c", "user.email=someone@example.com", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    fn commit(dir: &Path, file: &str, text: &[u8], message: &str) {
        std::fs::write(dir.join(file), text).unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", message]);
    }

    /// Makes a test clone: a public branch, an upstream with one commit of its own, and patches
    /// on top. The patches change text, add a binary file, rename a file and change a mode.
    fn clone(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("security-patches-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "public"]);
        git(&dir, &["config", "user.name", "Someone"]);
        git(&dir, &["config", "user.email", "someone@example.com"]);
        commit(&dir, "widget.txt", b"one\ntwo\n", "Add the widget");
        commit(&dir, "old.txt", b"moved\n", "Add a file to move");
        git(&dir, &["checkout", "-q", "-b", "base/main"]);
        commit(&dir, "LOCAL", b"kept here\n", "Keep a file here");
        git(&dir, &["checkout", "-q", "-b", "fixes/main"]);
        commit(&dir, "widget.txt", b"one\ntwo, checked\n", "widget: check the second line");
        commit(&dir, "blob.bin", &[0, 159, 146, 150, 255, 0, 1], "widget: add a binary fixture");
        git(&dir, &["mv", "old.txt", "new.txt"]);
        std::fs::set_permissions(dir.join("widget.txt"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        git(&dir, &["commit", "-q", "-am", "widget: move a file, and make one executable"]);
        git(&dir, &["remote", "add", "origin", "https://forge.example/acme/widget-fixes"]);
        git(&dir, &["remote", "add", "public", "https://forge.example/acme/widget"]);
        git(&dir, &["update-ref", "refs/remotes/public/main", "public"]);
        dir
    }

    fn releases() -> Releases {
        let set = Set { name: "fixes".into(), branch: "fixes/{line}".into(), upstream: "base/{line}".into(), source: None, ..Set::default() };
        let release = |slug: &str, branches: &[&str], released: Option<&str>| Release { name: slug.into(), slug: slug.into(), branches: branches.iter().map(|branch| branch.to_string()).collect(), released: released.map(String::from), ..Release::default() };
        Releases { sets: vec![set], releases: vec![release("next", &["release/v9"], None), release("old", &["release/v1"], Some("2098-01-01"))], ..Releases::default() }
    }

    #[test]
    fn the_patches_are_git_format_patch_s_and_apply_with_git_am_on_the_public_commit() {
        let dir = clone("am");
        let made = of_clone(&releases(), &dir, Some("public"), "now").unwrap();
        // Only the unreleased release's lines appear, not the released one's.
        assert_eq!(made.lines.iter().map(|line| line.line.as_str()).collect::<Vec<_>>(), ["main", "release/v9"]);
        assert_eq!(made.releases, releases().digest());
        let main = &made.lines[0];
        assert_eq!((main.problem.as_deref(), main.base.as_deref(), main.applies), (None, Some(git(&dir, &["rev-parse", "public"]).as_str()), true));
        assert_eq!(main.patches.iter().map(|patch| patch.name.as_str()).collect::<Vec<_>>(), ["0001-widget-check-the-second-line.patch", "0002-widget-add-a-binary-fixture.patch", "0003-widget-move-a-file-and-make-one-executable.patch"]);
        assert!(main.patches[1].text.contains("GIT binary patch") && main.patches[2].text.contains("rename from old.txt") && main.patches[2].text.contains("new mode 100755"));
        // Write the patches out and apply them with git am on the public commit. The result
        // matches the branch's tree.
        let patches = dir.join("out");
        std::fs::create_dir_all(&patches).unwrap();
        for patch in &main.patches {
            std::fs::write(patches.join(&patch.name), &patch.text).unwrap();
        }
        git(&dir, &["checkout", "-q", "--detach", main.base.as_deref().unwrap()]);
        let mut am = vec!["am", "-q", "--keep-cr"];
        let files: Vec<String> = main.patches.iter().map(|patch| patches.join(&patch.name).display().to_string()).collect();
        am.extend(files.iter().map(String::as_str));
        git(&dir, &am);
        // Only the upstream's own commit differs. No patch carries it.
        assert_eq!(git(&dir, &["diff", "--stat", "HEAD", "fixes/main", "--", ".", ":!LOCAL"]), "");
        // A line whose branches are missing reports it.
        assert!(made.lines[1].problem.as_deref().unwrap().contains("is not in the clone"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_branch_not_on_the_current_upstream_has_no_patches() {
        let dir = clone("rebase");
        git(&dir, &["checkout", "-q", "base/main"]);
        commit(&dir, "LOCAL", b"kept here, again\n", "Keep another file here");
        let made = of_clone(&releases(), &dir, Some("public"), "now").unwrap();
        assert_eq!((made.lines[0].patches.len(), made.lines[0].problem.as_deref()), (0, Some("the branch is not on the current upstream; rebase it")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn patches_that_do_not_apply_on_the_public_commit_say_so() {
        let dir = clone("conflict");
        // The upstream's own commit changes the line the patch changes, so the patch depends on it.
        git(&dir, &["checkout", "-q", "-B", "base/main", "public"]);
        commit(&dir, "widget.txt", b"one\ntwo, kept\n", "Keep a change here");
        git(&dir, &["checkout", "-q", "-B", "fixes/main", "base/main"]);
        commit(&dir, "widget.txt", b"one\ntwo, kept and checked\n", "widget: check it");
        let made = of_clone(&releases(), &dir, Some("public"), "now").unwrap();
        let main = &made.lines[0];
        assert!(!main.applies && main.problem.as_deref().unwrap().starts_with("`git am --keep-cr security-patch-set/main/*.patch` fails on"), "{main:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_repository_is_the_same_however_its_url_is_written() {
        let dir = Path::new("/nowhere");
        let of = |url: &str| place(url, dir);
        let urls = [
            "https://forge.example/acme/widget", "https://forge.example/acme/widget.git", "https://forge.example/acme/widget/", "https://forge.example/acme/widget.git/", "http://Forge.Example//acme/Widget",
            "https://someone:secret@forge.example:443/acme/widget", "ssh://git@forge.example/acme/widget.git", "ssh://git@forge.example:2222/acme/widget", "ssh://git@ssh.forge.example:443/acme/widget", "git@forge.example:acme/widget.git",
            "forge.example:/acme/widget", "git://www.forge.example/acme/widget", "git+ssh://git@forge.example/acme/widget", " https://forge.example./acme/./widget ",
        ];
        for url in urls {
            assert_eq!(of(url), "forge.example/acme/widget", "{url}");
        }
        for url in ["https://forge.example/acme/widget-fixes", "https://other.example/acme/widget", "git@forge.example:other/widget", "/acme/widget", "file:///forge.example/acme/widget"] {
            assert_ne!(of(url), of(urls[0]), "{url}");
        }
        for url in ["/a/widget", "/a/widget/", "/a/widget.git", "/a/widget/.git", "file:///a/widget", "file://localhost/a/widget.git"] {
            assert_eq!(of(url), "/a/widget", "{url}");
        }
        assert_eq!(of("../a/widget"), "/nowhere/../a/widget");
    }

    #[test]
    fn the_public_remote_is_of_another_repository_than_origin() {
        let dir = clone("same");
        let said = |remote: &str| of_clone(&releases(), &dir, Some(remote), "now").map(|_| ()).unwrap_err();
        assert!(said("origin").contains("other than origin"));
        for url in ["https://forge.example/acme/widget-fixes", "git@forge.example:acme/widget-fixes.git"] {
            git(&dir, &["remote", "set-url", "public", url]);
            assert_eq!(said("public"), "the public remote public is the same repository as origin", "{url}");
        }
        for url in ["https://forge.example/acme/%77idget-fixes", "https://forge.example/acme/widget-fixes?a=b", "https://forge.example/acme/widget-fixes#a", "https://forge.example/acme/widget/../widget-fixes", "ssh://git@altssh.forge.example/acme/widget-fixes"] {
            git(&dir, &["remote", "set-url", "public", url]);
            assert!(said("public").ends_with("same repository as origin"), "{url}");
        }
        // Any of its URLs, also as git rewrites it.
        git(&dir, &["remote", "set-url", "public", "https://forge.example/acme/widget"]);
        git(&dir, &["remote", "set-url", "--add", "public", "https://forge.example/acme/widget-fixes"]);
        assert!(said("public").ends_with("same repository as origin"));
        git(&dir, &["config", "--replace-all", "remote.public.url", "fixes:widget-fixes"]);
        assert!(of_clone(&releases(), &dir, Some("public"), "now").is_ok());
        git(&dir, &["config", "url.https://forge.example/acme/.insteadOf", "fixes:"]);
        assert!(said("public").ends_with("same repository as origin"));
        // A path to it, as of a clone of a clone.
        git(&dir, &["remote", "set-url", "origin", "."]);
        git(&dir, &["remote", "set-url", "public", dir.to_str().unwrap()]);
        assert!(said("public").ends_with("same repository as origin"));
        // An origin with no URL to fetch from can be any repository, the public one too.
        git(&dir, &["remote", "set-url", "public", "https://forge.example/acme/widget-fixes"]);
        for key in ["pushurl", "proxy"] {
            git(&dir, &["config", "--remove-section", "remote.origin"]);
            git(&dir, &["config", &format!("remote.origin.{key}"), "https://forge.example/acme/widget-fixes"]);
            assert!(said("public").contains("origin has no URL"), "{key}");
        }
        // One that has branches and no URL, so nothing says whose they are.
        git(&dir, &["config", "--remove-section", "remote.public"]);
        assert!(said("public").contains("has no URL"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_branch_with_no_patches_says_so() {
        let dir = clone("none");
        git(&dir, &["checkout", "-q", "-B", "fixes/main", "base/main"]);
        let main = of_clone(&releases(), &dir, Some("public"), "now").unwrap().lines.remove(0);
        assert_eq!((main.applies, main.problem.as_deref()), (false, Some("the branch has no patches")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_branch_with_a_merge_is_a_problem() {
        let dir = clone("merge");
        git(&dir, &["checkout", "-q", "-B", "side", "base/main"]);
        commit(&dir, "side.txt", b"a side\n", "widget: add a side");
        git(&dir, &["checkout", "-q", "-B", "fixes/main", "base/main"]);
        commit(&dir, "widget.txt", b"one\ntwo, checked\n", "widget: check the second line");
        git(&dir, &["merge", "-q", "--no-ff", "-m", "Merge the side", "side"]);
        let made = of_clone(&releases(), &dir, Some("public"), "now").unwrap();
        let main = &made.lines[0];
        assert!(!main.applies && main.patches.is_empty() && main.problem.as_deref().is_some_and(|problem| problem.contains("the branch has a merge commit")), "{main:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_patch_that_changes_nothing_is_a_problem() {
        let dir = clone("empty");
        git(&dir, &["checkout", "-q", "-B", "fixes/main", "base/main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "Hold the place"]);
        commit(&dir, "widget.txt", b"one\ntwo, checked\n", "widget: check the second line");
        let made = of_clone(&releases(), &dir, Some("public"), "now").unwrap();
        let main = &made.lines[0];
        assert_eq!((main.applies, main.problem.as_deref(), main.empty.as_slice()), (false, Some("git am stops on a patch that changes nothing: 0001-Hold-the-place.patch"), ["0001-Hold-the-place.patch".to_string()].as_slice()), "{main:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn files_with_crlf_line_ends_keep_them() {
        let dir = clone("crlf");
        git(&dir, &["checkout", "-q", "-B", "public", "public"]);
        commit(&dir, "dos.txt", b"one\r\ntwo\r\n", "Add a file with CRLF");
        git(&dir, &["update-ref", "refs/remotes/public/main", "public"]);
        git(&dir, &["checkout", "-q", "-B", "base/main"]);
        commit(&dir, "LOCAL", b"kept here\n", "Keep a file here");
        git(&dir, &["checkout", "-q", "-B", "fixes/main"]);
        commit(&dir, "dos.txt", b"one\r\ntwo, checked\r\n", "widget: change a file with CRLF");
        commit(&dir, "new.txt", b"new\r\n", "widget: add a file with CRLF");
        let main = &of_clone(&releases(), &dir, Some("public"), "now").unwrap().lines[0];
        assert_eq!((main.applies, main.problem.as_deref()), (true, None));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_files_the_patches_make_must_be_the_branch_s() {
        let dir = clone("files");
        let repo = gix::open(&dir).unwrap();
        let workshop = Workshop::new(&repo).unwrap();
        let (base, on, tip) = (git(&dir, &["rev-parse", "public"]), git(&dir, &["rev-parse", "base/main"]), git(&dir, &["rev-parse", "fixes/main"]));
        let mut patches = workshop.format_patch(&on, &tip).unwrap();
        assert_eq!(workshop.applies("main", (&base, &on, &tip), &patches), Ok(()));
        // Another text that applies as well, but for a space at the end of a line.
        patches[0].text = patches[0].text.replace("+two, checked\n", "+two, checked \n");
        assert!(workshop.applies("main", (&base, &on, &tip), &patches).unwrap_err().ends_with("do not give the branch's files"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_base_must_be_on_a_public_branch() {
        let dir = clone("public");
        let problem = |public: Option<&str>| {
            let main = of_clone(&releases(), &dir, public, "now").unwrap().lines.remove(0);
            assert_eq!(main.applies, main.problem.is_none());
            (main.public, main.problem.unwrap_or_default())
        };
        assert_eq!(problem(Some("public")), (Some("public/main".into()), String::new()));
        assert!(problem(None).1.contains("is not shown to be public: `--public` was not given"));
        // The public branch is at the base's parent, so the base is not on it.
        git(&dir, &["update-ref", "refs/remotes/public/main", "public~1"]);
        let (public, said) = problem(Some("public"));
        assert!(public.is_none() && said.ends_with("is on no branch of the public remote"), "{said}");
        // Any of the remote's branches shows it, as one for a release with the base in its past.
        git(&dir, &["update-ref", "refs/remotes/public/release/v9", "public"]);
        assert_eq!(problem(Some("public")).0.as_deref(), Some("public/release/v9"));
        // `origin` has the releases' own branches, so it is refused though it has the base.
        git(&dir, &["update-ref", "refs/remotes/origin/main", "public"]);
        for remote in ["origin", "", "a/b", "none"] {
            assert!(of_clone(&releases(), &dir, Some(remote), "now").is_err(), "{remote}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_clone_s_configuration_changes_nothing_and_the_clone_is_left_as_it_was() {
        let dir = clone("config");
        let made = of_clone(&releases(), &dir, Some("public"), "now").unwrap();
        assert!(made.lines[0].applies && !made.lines[0].patches[0].text.contains("\n-- \n"));
        let hostile = [
            ("format.notes", "true"), ("format.signature", "private"), ("format.attach", "true"), ("format.useAutoBase", "true"), ("format.suffix", ".txt"), ("format.coverLetter", "true"),
            ("format.subjectPrefix", "X"), ("format.headers", "X-Private: yes"), ("format.to", "someone@example.com"), ("format.signOff", "true"), ("format.thread", "true"), ("format.from", "true"),
            ("format.numbered", "false"), ("diff.noprefix", "true"), ("diff.context", "0"), ("diff.renames", "false"), ("diff.algorithm", "patience"), ("diff.external", "false"), ("core.abbrev", "40"),
            ("apply.whitespace", "fix"), ("am.threeWay", "true"), ("core.autocrlf", "true"), ("commit.gpgSign", "true"),
        ];
        for (key, value) in hostile {
            git(&dir, &["config", key, value]);
        }
        git(&dir, &["-c", "core.autocrlf=false", "notes", "add", "-m", "PRIVATE NOTE", "fixes/main"]);
        let hook = dir.join(".git/hooks/applypatch-msg");
        std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
        std::fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let state = || (git(&dir, &["for-each-ref"]), std::fs::read(dir.join(".git/HEAD")).unwrap(), std::fs::read(dir.join(".git/index")).unwrap());
        let before = state();
        assert_eq!(of_clone(&releases(), &dir, Some("public"), "now").unwrap(), made);
        assert!(state() == before && !dir.join(".git/worktrees").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_scratch_directory_is_private_and_removed() {
        use std::os::unix::fs::PermissionsExt;
        let scratch = Scratch::new().unwrap();
        let (dir, other) = (scratch.0.clone(), Scratch::new().unwrap().0.clone());
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::write(dir.join("a"), "a").unwrap();
        drop(scratch);
        assert!(dir != other && !dir.exists() && !other.exists());
    }
}
