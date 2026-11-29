use super::{Failure, Outcome};
use serde::Deserialize;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

/// A running process matching every given field.
///
/// `exe` needs permission to read the target's `/proc/<pid>/exe` link, which
/// in practice means the same user or root.
#[derive(Clone, Debug, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Process {
    /// Path of the executable.
    pub exe: Option<PathBuf>,
    /// Process name (`comm`, at most 15 bytes).
    pub name: Option<String>,
    /// Substring of the space-joined command line.
    pub cmdline: Option<String>,
    /// File holding the pid to match, rather than searching all processes.
    pub pidfile: Option<PathBuf>,
    /// User id the process runs as.
    pub uid: Option<u32>,
}

impl Process {
    pub fn validate(&self) -> Result<(), String> {
        // A user id alone would match any of that user's processes.
        if self.exe.is_none()
            && self.name.is_none()
            && self.cmdline.is_none()
            && self.pidfile.is_none()
        {
            return Err("process: one of exe, name, cmdline, pidfile is required".to_string());
        }
        if let Some(exe) = &self.exe {
            super::absolute(exe, "process: exe")?;
        }
        if let Some(pidfile) = &self.pidfile {
            super::absolute(pidfile, "process: pidfile")?;
        }
        if self.cmdline.as_deref() == Some("") {
            return Err("process: cmdline must not be empty".to_string());
        }
        // The kernel keeps 15 bytes of a name, so a longer one never matches.
        if self
            .name
            .as_ref()
            .is_some_and(|n| n.is_empty() || n.len() > 15)
        {
            return Err("process: name must be 1 to 15 bytes, as the kernel keeps it".to_string());
        }
        Ok(())
    }

    pub fn run(&self) -> Outcome {
        self.run_in(Path::new("/proc"))
    }

    fn run_in(&self, proc: &Path) -> Outcome {
        // Where /proc is mounted to show each user only their own
        // processes (`hidepid`), one that cannot be seen is not known to be
        // absent.
        const HIDDEN: &str = "other users' processes are hidden here";
        // That goes for the caller's own as well: one that has made itself
        // undumpable is hidden from the user it runs as.
        let hidden = proc == Path::new("/proc") && {
            let member = |gid| crate::trust::in_group(gid).unwrap_or(false);
            // The first process is there for all to see, unless it is so.
            !proc.join("1").exists()
                || fs::read_to_string(proc.join("self/mountinfo"))
                    .is_ok_and(|mounts| hides_others(&mounts, member))
        };
        // The prober is never what is being looked for. Whatever ran it
        // may be, and by command line may only seem to be: a shell running
        // `healthcheck envoy` has "envoy" on its command line too. Which
        // of the two cannot be told, so such a match is not gone by, and
        // nor is its being the only one taken for there being none. (Not
        // so where the program it runs is asked for as well, and is the
        // one: that is nothing it could only have been told.)
        let own = std::process::id();
        let mut ancestors = vec![own];
        if self.cmdline.is_some() {
            while let Some(parent) = ancestors.last().and_then(|pid| parent_of(proc, *pid)) {
                if parent == 0 || ancestors.contains(&parent) {
                    break;
                }
                ancestors.push(parent);
            }
        }
        let seems = |pid: u32| self.exe.is_none() && ancestors.contains(&pid) && pid != own;
        if let Some(pidfile) = &self.pidfile {
            // A pid and a newline, not however much the file may hold. One
            // byte more than that is read, so that a file holding more is
            // seen to, and is not taken for the part of it that fits.
            const MOST: usize = 32;
            let mut text = String::new();
            fs::File::open(pidfile)
                .and_then(|file| file.take(MOST as u64 + 1).read_to_string(&mut text))
                .map_err(|e| match e.kind() {
                    // No pidfile, no process. Nor is there one where what
                    // should be a directory on the way to it is not.
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
                        Failure::no(format!("pidfile: {e}"))
                    }
                    io::ErrorKind::InvalidData => "pidfile: not a pid".into(),
                    _ => format!("pidfile: {e}").into(),
                })?;
            let pid: u32 = (text.len() <= MOST)
                .then(|| text.trim())
                .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|digits| digits.parse().ok())
                .filter(|pid| *pid > 0)
                .ok_or("pidfile: not a pid")?;
            let dir = proc.join(pid.to_string());
            // One thread of a process has a place here as the process has,
            // and is not it.
            if thread_of_another(&dir, pid) {
                return Err(Failure::no("pidfile: no such process, or not a match"));
            }
            return match self.matches(&dir) {
                Match::Yes if seems(pid) => Err("only what ran the prober matches".into()),
                Match::Yes => Ok(()),
                // Hidden, the process named is not there to be seen: seen,
                // and not a match, it is known not to be one.
                Match::No if hidden && !dir.exists() => Err(HIDDEN.into()),
                // What a pidfile holds is not repeated, any more than
                // anything else that is read.
                Match::No => Err(Failure::no("pidfile: no such process, or not a match")),
                Match::Unknown => Err("pidfile: its process could not be examined".into()),
            };
        }
        let mut ran_this = false;
        let list = |e: io::Error| format!("{}: {e}", proc.display());
        let mut unexamined = false;
        for entry in fs::read_dir(proc).map_err(list)? {
            // A list that stops short is not one a process is known to be
            // missing from.
            let entry = entry.map_err(list)?;
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<u32>().ok())
            else {
                continue;
            };
            if pid == own {
                continue;
            }
            match self.matches(&entry.path()) {
                Match::Yes if seems(pid) => ran_this = true,
                Match::Yes => return Ok(()),
                Match::No => {}
                Match::Unknown => unexamined = true,
            }
        }
        if ran_this {
            return Err("only what ran the prober matches".into());
        }
        // One of those that could not be told apart may have been it.
        if unexamined {
            return Err("some processes could not be examined".into());
        }
        if hidden {
            return Err(HIDDEN.into());
        }
        Err(Failure::no("no matching process"))
    }

    /// Whether the process at `dir` matches every field. What can be read
    /// of any process is tried first, so that one which is plainly another
    /// is not left in doubt over what may not be read.
    fn matches(&self, dir: &Path) -> Match {
        // Whose it is can be read of any process, whatever else of it may
        // not, and so comes first: a process of another user is not the
        // one, with nothing more needing to be known of it.
        if let Some(uid) = self.uid {
            match user_of(dir) {
                Ok(Some(user)) if user == uid => {}
                Ok(_) => return Match::No,
                Err(()) => return Match::Unknown,
            }
        }
        match running(dir) {
            Some(Running::Yes) => {}
            // Its first thread has exited, and taken with it what says
            // which program this is and how it was run. Its name and user
            // can still be read, and are tried: beyond those, it may be
            // what is looked for and may not.
            Some(Running::Leaderless) if self.exe.is_some() || self.cmdline.is_some() => {
                let other = Process {
                    exe: None,
                    cmdline: None,
                    pidfile: None,
                    ..self.clone()
                };
                return match other.matches(dir) {
                    Match::No => Match::No,
                    _ => Match::Unknown,
                };
            }
            Some(Running::Leaderless) => {}
            Some(Running::No) => return Match::No,
            None => return Match::Unknown,
        }
        // A process that has gone since it was listed is not a match. One
        // that may not be looked at leaves it open, as does one that is
        // still there with something of it missing.
        let read = |result: io::Result<bool>| match result {
            Ok(true) => None,
            Ok(false) => Some(Match::No),
            // "No such file", and the kernel's other way of saying so.
            Err(e)
                if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH) =>
            {
                Some(match running(dir) {
                    Some(Running::No) => Match::No,
                    // A thread of the kernel's own runs no program, and
                    // was not run by any command: it is not what is
                    // looked for by either.
                    _ if kernel_thread(dir) => Match::No,
                    _ => Match::Unknown,
                })
            }
            Err(_) => Some(Match::Unknown),
        };
        if let Some(name) = &self.name {
            let same = fs::read(dir.join("comm"))
                .map(|comm| comm.strip_suffix(b"\n").unwrap_or(&comm) == name.as_bytes());
            if let Some(verdict) = read(same) {
                return verdict;
            }
        }
        if let Some(wanted) = &self.cmdline {
            // As much of it as could hold anything looked for, and no
            // more: it is as long as its process cares to make it.
            let mut raw = Vec::new();
            let all = fs::File::open(dir.join("cmdline"))
                .and_then(|file| file.take(MAX_CMDLINE).read_to_end(&mut raw));
            let within = all.map(|_| {
                // Each argument ends in a NUL: all but the last of those
                // stand between two, one of which may be empty.
                raw.strip_suffix(&[0])
                    .unwrap_or(&raw)
                    .split(|b| *b == 0)
                    .map(String::from_utf8_lossy)
                    .collect::<Vec<_>>()
                    .join(" ")
                    .contains(wanted.as_str())
            });
            match read(within) {
                // Not in what was read, of one too long to read whole.
                Some(Match::No) if raw.len() as u64 == MAX_CMDLINE => return Match::Unknown,
                Some(verdict) => return verdict,
                None => {}
            }
        }
        if let Some(exe) = &self.exe {
            let same = fs::read_link(dir.join("exe")).and_then(|link| {
                let (said, exe) = (link.as_os_str().as_bytes(), exe.as_os_str().as_bytes());
                if said == exe {
                    return Ok(true);
                }
                // The kernel appends this once the binary has been
                // replaced. A file can be named so as well, and then it is
                // that file which runs, and not the one asked for: told
                // apart by whether the file of that name is the one run.
                if said.strip_suffix(b" (deleted)") != Some(exe) {
                    return Ok(false);
                }
                match fs::metadata(&link) {
                    Ok(named) => {
                        let run = fs::metadata(dir.join("exe"))?;
                        Ok((named.dev(), named.ino()) != (run.dev(), run.ino()))
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
                    Err(e) if e.kind() == io::ErrorKind::NotADirectory => Ok(true),
                    Err(e) => Err(io::Error::new(io::ErrorKind::PermissionDenied, e)),
                }
            });
            if let Some(verdict) = read(same) {
                return verdict;
            }
        }
        Match::Yes
    }
}

/// Whether /proc is mounted so as to hide the processes of other users
/// from the caller, going by the mounts listed in `mountinfo`. `member`
/// says whether the caller is in a group, as one may be exempted.
fn hides_others(mountinfo: &str, member: impl Fn(u32) -> bool) -> bool {
    // `id parent dev root /proc options ... - proc source options`. The
    // last mounted at a place is the one that is seen there.
    let options = mountinfo.lines().rev().find_map(|line| {
        let (mount, filesystem) = line.split_once(" - ")?;
        let mut mount = mount.split(' ').skip(4);
        let mut filesystem = filesystem.split(' ');
        if mount.next()? != "/proc" || filesystem.next()? != "proc" {
            return None;
        }
        Some(format!("{},{}", mount.next()?, filesystem.nth(1)?))
    });
    let Some(options) = options else {
        return false;
    };
    let option = |name: &str| {
        options
            .split(',')
            .find_map(|option| option.strip_prefix(name)?.strip_prefix('='))
    };
    match option("hidepid") {
        // Shown, or shown and not to be read: reading is then refused, which
        // is taken for what it is where it happens.
        None | Some("0" | "off" | "1" | "noaccess") => false,
        // Hidden from all who could not trace them, whatever their group.
        Some("4" | "ptraceable") => true,
        // The group let off is root's, and goes unsaid, unless another is
        // named.
        Some(_) => !option("gid")
            .map_or(Some(0), |gid| gid.parse().ok())
            .is_some_and(member),
    }
}

/// Whether a process is the one looked for, where that could be told.
#[derive(Debug, PartialEq)]
enum Match {
    Yes,
    No,
    Unknown,
}

/// What follows the name in `/proc/<pid>/stat`: state, parent, and so on.
/// The name is in parentheses, and is whatever bytes the process chose:
/// parentheses, spaces, and not necessarily text.
///
/// `Ok(None)` if there is no such process, and `Err` if its record cannot
/// be read or made sense of.
fn stat_fields(dir: &Path) -> Result<Option<Vec<String>>, ()> {
    let stat = match fs::read(dir.join("stat")) {
        Ok(stat) => stat,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        // It was there to open, and gone by the time it was read.
        Err(e) if e.raw_os_error() == Some(libc::ESRCH) => return Ok(None),
        Err(_) => return Err(()),
    };
    let after = stat.iter().rposition(|byte| *byte == b')').ok_or(())? + 1;
    let rest = std::str::from_utf8(&stat[after..]).map_err(drop)?;
    let fields: Vec<String> = rest.split_whitespace().map(str::to_string).collect();
    // State and parent, at the least.
    if fields.len() < 2 {
        return Err(());
    }
    Ok(Some(fields))
}

/// The user a process runs as. `Ok(None)` if there is no such process, and
/// `Err` if it cannot be told.
///
/// Its status says, where that can be read. Where it may not be, the owner
/// of its directory is the same user: that, unlike what is in it, is not
/// made root's for a process that has made itself undumpable.
fn user_of(dir: &Path) -> Result<Option<u32>, ()> {
    match fs::read(dir.join("status")) {
        Ok(status) => {
            // `Uid:` real, effective, saved, filesystem.
            let effective = String::from_utf8_lossy(&status)
                .lines()
                .find_map(|line| line.strip_prefix("Uid:"))
                .and_then(|ids| ids.split_whitespace().nth(1)?.parse().ok());
            effective.map(Some).ok_or(())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound || e.raw_os_error() == Some(libc::ESRCH) => {
            // No status: no process, unless it is only that this is not
            // a /proc that has them, and then the owner is all there is.
            match fs::metadata(dir) {
                Ok(owner) => Ok(Some(owner.uid())),
                Err(_) => Ok(None),
            }
        }
        Err(_) => match fs::metadata(dir) {
            Ok(owner) => Ok(Some(owner.uid())),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(()),
        },
    }
}

/// Most of a command line that is read: more than any is, short of one
/// made long to be.
const MAX_CMDLINE: u64 = 1024 * 1024;

/// Whether `dir`, found as `pid`, is a thread of some other process, going
/// by the thread group its status names.
fn thread_of_another(dir: &Path, pid: u32) -> bool {
    fs::read(dir.join("status")).is_ok_and(|status| {
        String::from_utf8_lossy(&status)
            .lines()
            .find_map(|line| line.strip_prefix("Tgid:"))
            .and_then(|group| group.trim().parse::<u32>().ok())
            .is_some_and(|group| group != pid)
    })
}

/// Whether `dir` is of one of the kernel's own threads, going by the flags
/// in its record.
fn kernel_thread(dir: &Path) -> bool {
    const PF_KTHREAD: u64 = 0x0020_0000;
    stat_fields(dir)
        .ok()
        .flatten()
        .and_then(|fields| fields.get(6)?.parse::<u64>().ok())
        .is_some_and(|flags| flags & PF_KTHREAD != 0)
}

/// The pid of the parent of `pid`.
fn parent_of(proc: &Path, pid: u32) -> Option<u32> {
    stat_fields(&proc.join(pid.to_string())).ok()??[1]
        .parse()
        .ok()
}

/// Whether `dir` is the `/proc` entry of a process that is still running. An
/// exited process keeps its entry, and its name, until it has been reaped.
/// `None` if that cannot be told.
fn running(dir: &Path) -> Option<Running> {
    match stat_fields(dir) {
        // A process whose first thread has exited shows as a zombie for as
        // long as its others run. Further along the record is how many
        // threads it has: a zombie that is all there is has one.
        Ok(Some(fields)) if fields[0].starts_with('Z') => {
            let threads = fields.get(17).and_then(|count| count.parse::<u32>().ok());
            Some(if threads.is_some_and(|count| count > 1) {
                Running::Leaderless
            } else {
                Running::No
            })
        }
        Ok(Some(fields)) if fields[0].starts_with(['X', 'x']) => Some(Running::No),
        Ok(Some(_)) => Some(Running::Yes),
        Ok(None) => Some(Running::No),
        Err(()) => None,
    }
}

#[derive(Debug, PartialEq)]
enum Running {
    Yes,
    /// Its first thread has exited, and others have not.
    Leaderless,
    No,
}

impl fmt::Display for Process {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "process")?;
        if let Some(exe) = &self.exe {
            write!(f, " exe={}", exe.display())?;
        }
        if let Some(name) = &self.name {
            write!(f, " name={name}")?;
        }
        if let Some(cmdline) = &self.cmdline {
            write!(f, " cmdline={cmdline:?}")?;
        }
        if let Some(pidfile) = &self.pidfile {
            write!(f, " pidfile={}", pidfile.display())?;
        }
        if let Some(uid) = self.uid {
            write!(f, " uid={uid}")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use tempfile::TempDir;

    fn fake_proc() -> TempDir {
        let dir = TempDir::new().unwrap();
        let add = |pid: &str, exe: &str, comm: &str, cmdline: &[u8]| {
            let p = dir.path().join(pid);
            fs::create_dir(&p).unwrap();
            let state = if comm == "gone" { 'Z' } else { 'S' };
            fs::write(p.join("stat"), format!("{pid} ({comm}) {state} 1 1\n")).unwrap();
            symlink(exe, p.join("exe")).unwrap();
            fs::write(p.join("comm"), format!("{comm}\n")).unwrap();
            fs::write(p.join("cmdline"), cmdline).unwrap();
            let user = fs::metadata(&p).unwrap().uid();
            fs::write(
                p.join("status"),
                format!("Name:\t{comm}\nUid:\t{user}\t{user}\t{user}\t{user}\nGid:\t1\t1\t1\t1\n"),
            )
            .unwrap();
        };
        add(
            "7",
            "/usr/local/bin/envoy",
            "envoy",
            b"envoy\0-c\0/etc/envoy.yaml\0",
        );
        add("9", "/usr/bin/old (deleted)", "old", b"old\0--serve\0");
        add("11", "/usr/bin/gone", "gone", b"");
        fs::create_dir(dir.path().join("sys")).unwrap();
        dir
    }

    fn probe(yaml: &str) -> Process {
        serde_yaml::from_str(yaml).unwrap()
    }

    #[test]
    fn matches_by_field() {
        let proc = fake_proc();
        for yaml in [
            "exe: /usr/local/bin/envoy",
            "name: envoy",
            "cmdline: -c /etc/envoy.yaml",
            "{exe: /usr/local/bin/envoy, name: envoy, cmdline: envoy}",
            "exe: /usr/bin/old",
        ] {
            assert_eq!(probe(yaml).run_in(proc.path()), Ok(()), "{yaml}");
        }
    }

    #[test]
    fn all_fields_must_match_one_process() {
        let proc = fake_proc();
        for yaml in [
            "exe: /usr/local/bin/nginx",
            "name: env",
            "cmdline: nope",
            "{exe: /usr/local/bin/envoy, name: old}",
        ] {
            assert!(probe(yaml).run_in(proc.path()).is_err(), "{yaml}");
        }
    }

    #[test]
    fn an_exited_process_does_not_match() {
        let proc = fake_proc();
        assert!(probe("name: gone").run_in(proc.path()).is_err());
        let pidfile = proc.path().join("pidfile");
        fs::write(&pidfile, "11").unwrap();
        let by_pid = probe(&format!("pidfile: {}", pidfile.display()));
        assert!(by_pid.run_in(proc.path()).is_err());

        let stat = |record: &[u8]| {
            fs::write(proc.path().join("7/stat"), record).unwrap();
            running(&proc.path().join("7"))
        };
        assert_eq!(stat(b"7 (envoy) S 1 1"), Some(Running::Yes));
        assert_eq!(stat(b"7 (a) b) R 1 1"), Some(Running::Yes));
        assert_eq!(stat(b"7 (a) b) Z 1 1"), Some(Running::No));
        assert_eq!(stat(b"7 (envoy) X 1 1"), Some(Running::No));
        // Its first thread gone, and three more still at work.
        let threads =
            |count: u32| format!("7 (envoy) Z 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 {count} 0");
        assert_eq!(stat(threads(4).as_bytes()), Some(Running::Leaderless));
        assert_eq!(stat(threads(1).as_bytes()), Some(Running::No));
        // A name is whatever bytes the process chose for it.
        assert_eq!(stat(b"7 (\xff\xfe \n) x) S 1 1"), Some(Running::Yes));
        assert_eq!(parent_of(proc.path(), 7), Some(1));
        // A record that makes no sense is not a process known to be gone.
        assert_eq!(stat(b"garbage"), None);
        assert_eq!(stat(b"7 (envoy)"), None);
        assert_eq!(running(&proc.path().join("404")), Some(Running::No));
    }

    #[test]
    fn matches_the_user_it_runs_as() {
        let proc = fake_proc();
        let own = fs::metadata(proc.path().join("7")).unwrap().uid();
        let as_user = |uid: u32| probe(&format!("{{name: envoy, uid: {uid}}}"));
        assert_eq!(as_user(own).run_in(proc.path()), Ok(()));
        assert!(as_user(own.wrapping_add(1)).run_in(proc.path()).is_err());
        assert_eq!(
            as_user(own).to_string(),
            format!("process name=envoy uid={own}")
        );
    }

    #[test]
    fn the_user_is_what_the_status_says() {
        // As of a process that has made itself undumpable: its directory
        // is root's, or anyone's, and its status still says whose it is.
        let proc = fake_proc();
        let own = fs::metadata(proc.path().join("7")).unwrap().uid();
        let (real, effective) = (own.wrapping_add(5), own.wrapping_add(6));
        fs::write(
            proc.path().join("7/status"),
            format!("Name:\tenvoy\nUid:\t{real}\t{effective}\t{real}\t{real}\n"),
        )
        .unwrap();
        let as_user = |uid: u32| probe(&format!("{{name: envoy, uid: {uid}}}")).run_in(proc.path());
        // The user it acts as, not the one it began as, nor the owner.
        assert_eq!(as_user(effective), Ok(()));
        assert!(as_user(real).unwrap_err().known);
        assert!(as_user(own).unwrap_err().known);
        assert_eq!(user_of(&proc.path().join("7")), Ok(Some(effective)));
        // A status that does not say is not an answer.
        fs::write(proc.path().join("7/status"), "Name:\tenvoy\n").unwrap();
        assert_eq!(user_of(&proc.path().join("7")), Err(()));
        assert!(!as_user(effective).unwrap_err().known);
        assert_eq!(user_of(&proc.path().join("404")), Ok(None));
    }

    #[test]
    fn a_process_of_another_user_is_ruled_out_unread() {
        // As where /proc lets the processes of others be seen and not
        // read (`hidepid=1`): this one's record cannot be.
        let proc = fake_proc();
        let own = fs::metadata(proc.path().join("7")).unwrap().uid();
        fs::remove_file(proc.path().join("7/stat")).unwrap();
        fs::create_dir(proc.path().join("7/stat")).unwrap();
        let outcome = |uid: u32| {
            let failure = probe(&format!("{{name: envoy, uid: {uid}}}"))
                .run_in(proc.path())
                .unwrap_err();
            (failure.known, failure.reason)
        };
        // Another user's: not the one looked for, and known not to be.
        let (known, reason) = outcome(own.wrapping_add(1));
        assert!(known, "{reason}");
        assert_eq!(reason, "no matching process");
        // The right user's, and unreadable: it may be.
        let (known, reason) = outcome(own);
        assert!(!known, "{reason}");
    }

    #[test]
    fn whatever_ran_the_prober_is_not_matched_by_command_line() {
        // The prober (this process), a shell that ran it, and that shell's
        // parent. All three have the looked-for word on their command line.
        let proc = TempDir::new().unwrap();
        let own = std::process::id();
        let add = |pid: u32, parent: u32, comm: &str| {
            let p = proc.path().join(pid.to_string());
            fs::create_dir(&p).unwrap();
            fs::write(p.join("stat"), format!("{pid} ({comm}) S {parent} 1\n")).unwrap();
            fs::write(p.join("comm"), format!("{comm}\n")).unwrap();
            fs::write(p.join("cmdline"), b"sh\0-c\0healthcheck envoy\0").unwrap();
        };
        let (shell, outer) = (own.wrapping_add(1000), own.wrapping_add(2000));
        add(own, shell, "healthcheck");
        add(shell, outer, "sh");
        add(outer, 0, "sh");
        // Whether one of them is what is looked for, or only says its
        // name, cannot be told: it is neither found nor known to be gone.
        assert_eq!(
            probe("cmdline: envoy").run_in(proc.path()),
            Err("only what ran the prober matches".into())
        );
        // What none of them says is known not to be there.
        assert_eq!(
            probe("cmdline: nginx").run_in(proc.path()),
            Err(Failure::no("no matching process"))
        );
        // Asked for by the program it runs as well, the shell is itself.
        let shell_exe = proc.path().join(shell.to_string()).join("exe");
        std::os::unix::fs::symlink("/bin/sh", &shell_exe).unwrap();
        assert_eq!(
            probe("{cmdline: envoy, exe: /bin/sh}").run_in(proc.path()),
            Ok(())
        );
        fs::remove_file(&shell_exe).unwrap();
        // Named by a pidfile, it is no more surely the one.
        let pidfile = proc.path().join("pidfile");
        fs::write(&pidfile, format!("{shell}\n")).unwrap();
        let by_pidfile = format!("{{cmdline: envoy, pidfile: {}}}", pidfile.display());
        assert_eq!(
            probe(&by_pidfile).run_in(proc.path()),
            Err("only what ran the prober matches".into())
        );
        // By name they are fair game: only the prober itself is left out.
        assert_eq!(probe("name: sh").run_in(proc.path()), Ok(()));
        assert!(probe("name: healthcheck").run_in(proc.path()).is_err());

        // Something else with the word is found.
        add(own.wrapping_add(3000), 1, "envoy");
        assert_eq!(probe("cmdline: envoy").run_in(proc.path()), Ok(()));
    }

    #[test]
    fn a_file_named_as_if_deleted_is_not_the_one_without_the_name() {
        let proc = TempDir::new().unwrap();
        let bin = TempDir::new().unwrap();
        let dir = proc.path().join("7");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("stat"), "7 (app) S 0 1\n").unwrap();
        let service = bin.path().join("service");
        let wanted = Process {
            exe: Some(service.clone()),
            ..Default::default()
        };
        // Replaced since it was run: the name is there no longer.
        let marked = bin.path().join("service (deleted)");
        std::os::unix::fs::symlink(&marked, dir.join("exe")).unwrap();
        assert_eq!(wanted.run_in(proc.path()), Ok(()));
        // Or is there again, as another file than the one running.
        fs::write(&service, "new").unwrap();
        assert_eq!(wanted.run_in(proc.path()), Ok(()));
        // A file of that very name, running: not the one asked for.
        fs::write(&marked, "other").unwrap();
        assert_eq!(
            wanted.run_in(proc.path()),
            Err(Failure::no("no matching process"))
        );
        // Asked for by its own name, it is itself.
        let literal = Process {
            exe: Some(marked),
            ..Default::default()
        };
        assert_eq!(literal.run_in(proc.path()), Ok(()));
    }

    #[test]
    fn a_command_line_keeps_its_empty_arguments() {
        let proc = TempDir::new().unwrap();
        let dir = proc.path().join("7");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("stat"), "7 (app) S 0 1\n").unwrap();
        fs::write(dir.join("comm"), "app\n").unwrap();
        fs::write(dir.join("cmdline"), b"app\0--flag\0\0value\0").unwrap();
        let found = |yaml: &str| probe(yaml).run_in(proc.path());
        assert_eq!(found("cmdline: 'app --flag  value'"), Ok(()));
        assert_eq!(found("cmdline: '--flag  v'"), Ok(()));
        assert_eq!(
            found("cmdline: 'app --flag value'"),
            Err(Failure::no("no matching process"))
        );
        // The end of the last is not a space after it.
        assert_eq!(
            found("cmdline: 'value '"),
            Err(Failure::no("no matching process"))
        );
    }

    #[test]
    fn a_process_that_cannot_be_examined_is_not_a_no() {
        let proc = fake_proc();
        // As for another user's process: its executable may not be read.
        fs::remove_file(proc.path().join("7/exe")).unwrap();
        fs::create_dir(proc.path().join("7/exe")).unwrap();
        let unknown = |yaml: &str| {
            let failure = probe(yaml).run_in(proc.path()).unwrap_err();
            (failure.known, failure.reason)
        };
        // It may be the one: nobody can say.
        let (known, reason) = unknown("exe: /usr/local/bin/envoy");
        assert!(!known, "{reason}");
        assert_eq!(reason, "some processes could not be examined");
        // What can be read already rules it out.
        let (known, reason) = unknown("{exe: /usr/local/bin/envoy, name: nginx}");
        assert!(known, "{reason}");
        assert_eq!(reason, "no matching process");
        // And another that does match is still found.
        assert_eq!(probe("exe: /usr/bin/old").run_in(proc.path()), Ok(()));

        let pidfile = proc.path().join("pidfile");
        fs::write(&pidfile, "7").unwrap();
        let by_pid = format!(
            "{{pidfile: {}, exe: /usr/local/bin/envoy}}",
            pidfile.display()
        );
        let (known, reason) = unknown(&by_pid);
        assert!(!known, "{reason}");
        assert_eq!(reason, "pidfile: its process could not be examined");
        fs::write(&pidfile, "404").unwrap();
        assert!(unknown(&by_pid).0);
        fs::remove_file(&pidfile).unwrap();
        assert!(unknown(&by_pid).0);
        // Nor can there be one beneath what is a file.
        fs::write(&pidfile, "7").unwrap();
        let beneath = format!("{{pidfile: {}/pid}}", pidfile.display());
        assert!(unknown(&beneath).0);
    }

    #[test]
    fn knows_when_other_users_processes_are_hidden() {
        let mounted = |options: &str| {
            format!(
                "22 28 0:21 / /sys rw,nosuid - sysfs sysfs rw\n23 28 0:22 / /proc rw,nosuid,nodev,noexec,relatime shared:5 - proc proc {options}\n30 28 0:27 / /proc/sys ro - proc proc rw,hidepid=2\n"
            )
        };
        let hides = |options: &str| hides_others(&mounted(options), |gid| gid == 1000);
        assert!(!hides("rw"));
        assert!(!hides("rw,hidepid=0"));
        assert!(!hides("rw,hidepid=off"));
        assert!(!hides("rw,hidepid=1"));
        assert!(!hides("rw,hidepid=noaccess"));
        for hidden in ["2", "invisible", "something-new"] {
            assert!(hides(&format!("rw,hidepid={hidden}")), "{hidden}");
            // Unless the caller is in the group that is let see.
            assert!(!hides(&format!("rw,gid=1000,hidepid={hidden}")), "{hidden}");
            assert!(hides(&format!("rw,gid=1001,hidepid={hidden}")), "{hidden}");
            assert!(hides(&format!("rw,gid=lots,hidepid={hidden}")), "{hidden}");
            // Which is root's, where none is named.
            let roots = |options: &str| hides_others(&mounted(options), |gid| gid == 0);
            assert!(!roots(&format!("rw,hidepid={hidden}")), "{hidden}");
            assert!(roots(&format!("rw,gid=1000,hidepid={hidden}")), "{hidden}");
        }
        // No group is let see what it could not trace.
        for hidden in ["4", "ptraceable"] {
            assert!(hides(&format!("rw,hidepid={hidden}")), "{hidden}");
            assert!(hides(&format!("rw,gid=1000,hidepid={hidden}")), "{hidden}");
        }
        // As a mount option and not one of the filesystem.
        let per_mount = "23 28 0:22 / /proc rw,hidepid=invisible - proc proc rw\n";
        assert!(hides_others(per_mount, |_| false));
        // The mount seen at /proc is the last made there.
        let remounted = format!(
            "{}{}",
            mounted("rw,hidepid=2"),
            "40 28 0:30 / /proc rw - proc proc rw\n"
        );
        assert!(!hides_others(&remounted, |_| false));
        assert!(!hides_others("", |_| false));
        assert!(!hides_others("garbage\n", |_| false));
        // Whatever this system does, it can be read.
        let real = fs::read_to_string("/proc/self/mountinfo").unwrap();
        let _ = hides_others(&real, |_| false);
    }

    #[test]
    fn a_process_without_its_first_thread_is_still_there() {
        // As the kernel shows it: a zombie by state, with threads at work,
        // no executable to be read and an empty command line.
        let proc = fake_proc();
        let dir = proc.path().join("7");
        fs::write(
            dir.join("stat"),
            "7 (envoy) Z 1 1 1 0 -1 0 0 0 0 0 0 0 0 0 20 0 4 0\n",
        )
        .unwrap();
        fs::remove_file(dir.join("exe")).unwrap();
        fs::write(dir.join("cmdline"), b"").unwrap();
        let found = |yaml: &str| probe(yaml).run_in(proc.path());
        // By what can still be read of it, it is found.
        assert_eq!(found("name: envoy"), Ok(()));
        // By what cannot, nobody can say: it is not known to be gone.
        for yaml in [
            "exe: /usr/local/bin/envoy",
            "cmdline: /etc/envoy.yaml",
            "{name: envoy, exe: /usr/local/bin/envoy}",
            "{name: envoy, cmdline: nothing-like-it}",
        ] {
            let failure = found(yaml).unwrap_err();
            assert!(!failure.known, "{yaml}: {failure}");
        }
        // Unless what can be read already rules it out.
        let failure = found("{name: nginx, exe: /usr/local/bin/envoy}").unwrap_err();
        assert!(failure.known, "{failure}");
    }

    #[test]
    fn something_missing_of_a_process_still_there_is_not_a_no() {
        let proc = fake_proc();
        // Still running, by its record, and yet its executable is not there
        // to be read.
        fs::remove_file(proc.path().join("7/exe")).unwrap();
        let failure = probe("exe: /usr/local/bin/envoy")
            .run_in(proc.path())
            .unwrap_err();
        assert!(!failure.known, "{failure}");
        // One of the kernel's own threads never had one, and is no match.
        fs::write(
            proc.path().join("7/stat"),
            "7 (kworker/0:1) S 2 0 0 0 -1 69238880 0 0 0 0 0 0 0 0 20 0 1 0\n",
        )
        .unwrap();
        let failure = probe("exe: /usr/local/bin/envoy")
            .run_in(proc.path())
            .unwrap_err();
        assert!(failure.known, "{failure}");
        // Gone altogether, it is a no.
        fs::remove_dir_all(proc.path().join("7")).unwrap();
        let failure = probe("exe: /usr/local/bin/envoy")
            .run_in(proc.path())
            .unwrap_err();
        assert!(failure.known, "{failure}");
    }

    #[test]
    fn matches_a_name_that_is_not_text() {
        let proc = fake_proc();
        fs::write(proc.path().join("7/comm"), b"env\xffoy\n").unwrap();
        assert!(probe("name: envoy").run_in(proc.path()).is_err());
        assert_eq!(
            probe("exe: /usr/local/bin/envoy").run_in(proc.path()),
            Ok(())
        );
    }

    #[test]
    fn pidfile_selects_the_process() {
        let proc = fake_proc();
        let pidfile = proc.path().join("pidfile");
        let with = |extra: &str| probe(&format!("{{pidfile: {}{extra}}}", pidfile.display()));

        fs::write(&pidfile, "7\n").unwrap();
        assert_eq!(with("").run_in(proc.path()), Ok(()));
        assert_eq!(with(", name: envoy").run_in(proc.path()), Ok(()));
        assert!(with(", name: old").run_in(proc.path()).is_err());

        fs::write(&pidfile, "8\n").unwrap();
        assert!(with("").run_in(proc.path()).is_err());
        for junk in [
            "junk",
            "0",
            "-7",
            "7 and then a great deal more than a pid",
            "\u{0}",
        ] {
            fs::write(&pidfile, junk).unwrap();
            assert_eq!(
                with("").run_in(proc.path()),
                Err("pidfile: not a pid".into()),
                "{junk:?}"
            );
        }
        // A pid, and far enough after it to be past what is read, more.
        // What fits is all there is, or the file is not a pidfile.
        fs::write(&pidfile, format!("7{}", " ".repeat(31))).unwrap();
        assert_eq!(with("").run_in(proc.path()), Ok(()));
        for more in [" ", "x", "\n", "8"] {
            fs::write(&pidfile, format!("7{}{more}", " ".repeat(31))).unwrap();
            assert_eq!(
                with("").run_in(proc.path()),
                Err("pidfile: not a pid".into()),
                "{more:?}"
            );
        }
        fs::write(&pidfile, [0xff, 0xfe]).unwrap();
        assert_eq!(
            with("").run_in(proc.path()),
            Err("pidfile: not a pid".into())
        );
        fs::remove_file(&pidfile).unwrap();
        assert!(with("").run_in(proc.path()).is_err());
    }

    #[test]
    fn reads_the_real_proc_but_never_matches_itself() {
        let exe = fs::read_link("/proc/self/exe").unwrap();
        let dir = TempDir::new().unwrap();
        let pidfile = dir.path().join("pidfile");
        fs::write(&pidfile, std::process::id().to_string()).unwrap();

        // A pidfile names the process outright, so this one can be found.
        let named = Process {
            exe: Some(exe.clone()),
            pidfile: Some(pidfile),
            ..Default::default()
        };
        assert_eq!(named.run(), Ok(()));

        // A search skips the prober itself. Nothing else runs this binary
        // with this test's name on its command line.
        let searched = Process {
            exe: Some(exe),
            cmdline: Some("reads_the_real_proc_but_never_matches_itself".into()),
            ..Default::default()
        };
        assert_eq!(searched.run(), Err(Failure::no("no matching process")));
    }

    #[test]
    fn requires_a_field() {
        assert!(Process::default().validate().is_err());
        assert!(probe("name: x").validate().is_ok());
        assert!(probe("name: ''").validate().is_err());
        assert!(probe("name: sixteen-bytes-xx").validate().is_err());
        assert!(probe("name: fifteen-bytes-x").validate().is_ok());
        assert!(probe("cmdline: ''").validate().is_err());
        assert!(probe("exe: ''").validate().is_err());
        assert!(probe("pidfile: ''").validate().is_err());
        assert!(probe("exe: envoy").validate().is_err());
        assert!(probe("exe: \"/usr/bin/a\\0b\"").validate().is_err());
        assert!(probe("pidfile: run/envoy.pid").validate().is_err());
        assert!(probe("uid: 101").validate().is_err());
        assert!(probe("{name: envoy, uid: 101}").validate().is_ok());
    }
}
