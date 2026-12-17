//! The rotation of who is on-call, from the command line: who is, what the site and calendars
//! read of it, and changing who is in it, as it is kept as YAML. And what whoever is on-call has
//! to do, as `tasks`.

mod badge;
mod tasks;

use crate::Rotation;
use std::path::Path;

pub const USAGE: &str = "\
Usage: oncall <command> ...

  who <rotation.yaml> [<YYYY-MM-DD>]
      Who is on-call today, or on a day.
  check <rotation.yaml>
      What is wrong with the rotation, if anything is.
  publish <rotation.yaml> <directory> [--source <url>]
      Write rotation.json, which the site reads, and rotation.ics, a calendar to subscribe to.
      The source is where the rotation is kept, which the site links to.
  add <rotation.yaml> <login> [--on <YYYY-MM-DD>]
      Add someone, last: their first week is after everyone else's next.
  replace <rotation.yaml> <login> <login> [--on <YYYY-MM-DD>]
      Put someone in the place of someone else.
  remove <rotation.yaml> <login> [--substitute <login>] [--dirty] [--on <YYYY-MM-DD>]
      Remove someone. If their next week is within 8 weeks, a substitute has it instead and
      nobody else's week moves until after it, or else --dirty lets those weeks move.
      Each of these three changes who is on-call from today, or from a later day with --on,
      which is the first day of a week of the rotation: it is as if it was done on that day,
      and the days until then are kept as they are, so it can be done ahead of time.
  tasks --repo <owner/name> --pulls <json> --issues <json> --deploys <json>
        --maintainers <file> --out <tasks.json> [--reviews <json>] [<rules>]
        [--now <YYYY-MM-DDTHH:MM:SSZ>]
      Write tasks.json, which the site reads, of what is to be done: the pull requests no
      maintainer is assigned, those whose review is stalled, the issues to triage, and the runs
      waiting to be approved, but for those of drafts. Each <json> is as `gh api --paginate`
      gives it: the open pull requests, the issues to triage, and the runs waiting to be
      approved. The maintainers are a login a line. The reviews, if they are given, are as
      `gh api graphql --paginate` gives the number, reviewDecision, comments and reviewThreads
      (totalCount of each), and latestOpinionatedReviews (state and author's login) of the
      open pull requests; and, if their CI is to be shown, mergeable, baseRefName, and the
      latest commit's statusCheckRollup (state, and of its contexts, pageInfo's hasNextPage, and
      the name, status, conclusion, startedAt and checkSuite's app and workflow databaseId,
      or context and state, of each).
      Of each, only numbers, logins, times and titles are kept. The rules are:
        --skip-author <login>            Whose pull requests are not waiting, such as bots'.
                                         It may be given more than once.
        --waiting-label-prefix <prefix>  Pull requests with a label starting with it are
                                         waiting on their authors.
        --owned-label <label>            Pull requests with it need no maintainer.
        --ci-waiting-check <name>        A check which waits on somebody, such as to approve
                                         the CI, so the CI is waiting while it has not passed,
                                         if nothing else failed. It may be given more than
                                         once.
        --ci-required-check <branch>:<name>
                                         A check required of pull requests into the branch,
                                         so the CI has not run while it is not reported. It
                                         may be given more than once.
        --slo-hours <hours>              How long a review is due in (24),
        --slo-monday-hours <hours>       and on a Monday (72).
        --stalled-after-hours <hours>    How long after it is due it is stalled (36).
  badge --rotation <rotation.yaml> --tasks <tasks.json> --reports <directory> --out <badge.svg>
        [--checked <checked.json>] [--tests <directory>] [--avatar <image> [--avatar-of <login>]]
        [--now <YYYY-MM-DDTHH:MM:SSZ>]
      Write who is on-call as an SVG image, for a page that can only show an image. The
      image says `on-call` in the colour the site shows, then who it is. The reports and
      the test results are each a directory of <YYYY-MM>.json files, as the site reads
      them. The directories need this month and the month before. Give --tests if the site
      has test results, or the colour may differ from the site's.
      The avatar is a small PNG, JPEG or GIF (64 KiB at most), and the image holds a copy.
      --avatar-of names whose picture it is: the badge leaves the picture out if somebody
      else is on-call by then.
      The command warns about each input it cannot use. Reports or test results it cannot
      read are left out of the colour, as on the site. Task lists it cannot read make the
      badge overdue, and task lists more than 6 hours old count as overdue where they are
      empty, as on the site. This month's report counts as out of date only if both it
      and --checked, the time the reports were last checked, are more than 6 hours old.
      The file holds that time as `checked`, as YYYY-MM-DDTHH:MM:SSZ. Without --checked,
      or if the file cannot be used, the time the task lists were made stands in.
";

/// What is said at the top of the rotation, as it is written.
const HEADER: &str = "\
# Who is on-call: those in `rotation`, for a week each from `start_date`, in turn.
#
# An override gives some days to someone else, and can be added here by hand:
#
# overrides:
# - start_date: 2026-03-01
#   duration_days: 3
#   oncall: someone
#   reason: Why, which is optional
#
# Who is in the rotation is changed with `oncall add`, `oncall replace` and `oncall remove`,
# which keep who is on-call soon as it was, and write this file again, without what else was
# written in it.
";

/// The arguments, apart from the options, which are named and may have a value.
struct Args<'a> {
    given: Vec<&'a str>,
    source: Option<&'a str>,
    substitute: Option<&'a str>,
    on: Option<&'a str>,
    dirty: bool,
}

impl<'a> Args<'a> {
    fn parse(args: &'a [String]) -> Result<Args<'a>, String> {
        let mut parsed = Args { given: Vec::new(), source: None, substitute: None, on: None, dirty: false };
        let mut args = args.iter().map(String::as_str);
        while let Some(arg) = args.next() {
            // Which is not another option, as one left out would otherwise take the next as its own.
            let mut value = || args.next().filter(|value| !value.starts_with('-')).ok_or_else(|| format!("{arg} needs a value"));
            match arg {
                "--source" => parsed.source = Some(value()?),
                "--substitute" => parsed.substitute = Some(value()?),
                "--on" => parsed.on = Some(value()?),
                "--dirty" => parsed.dirty = true,
                _ if arg.starts_with('-') => return Err(format!("Unknown option: {arg}\n\n{USAGE}")),
                _ => parsed.given.push(arg),
            }
        }
        Ok(parsed)
    }

    /// The arguments after the command and the rotation, which there must be `least` to `most` of.
    fn rest(&self, least: usize, most: usize) -> Result<&[&'a str], String> {
        let rest = self.given.get(2..).unwrap_or_default();
        if (least..=most).contains(&rest.len()) { Ok(rest) } else { Err(USAGE.to_string()) }
    }
}

/// A text as YAML has it: as it is, if it is a day or could only be read as itself, or else
/// quoted.
fn scalar(text: &str) -> String {
    let plain = crusti_sdk::model::day_number(text).is_some()
        || text.starts_with(|c: char| c.is_ascii_alphabetic())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        && !matches!(text.to_ascii_lowercase().as_str(), "true" | "false" | "null" | "yes" | "no" | "on" | "off" | "y" | "n");
    // As JSON quotes it, which is YAML as well.
    if plain { text.to_string() } else { serde_json::Value::from(text).to_string() }
}

/// The rotation as it is kept.
pub fn to_yaml(rotation: &Rotation) -> String {
    let mut yaml = format!("{HEADER}\nstart_date: {}\nupdated: {}\nrotation:\n", scalar(&rotation.start_date), scalar(&rotation.updated));
    for login in &rotation.rotation {
        yaml.push_str(&format!("- {}\n", scalar(login)));
    }
    if !rotation.overrides.is_empty() {
        yaml.push_str("overrides:\n");
    }
    for over in &rotation.overrides {
        yaml.push_str(&format!(
            "- start_date: {}\n  duration_days: {}\n  oncall: {}\n",
            scalar(&over.start_date),
            over.duration_days,
            scalar(&over.oncall)
        ));
        if let Some(reason) = &over.reason {
            yaml.push_str(&format!("  reason: {}\n", scalar(reason)));
        }
    }
    yaml
}

fn read(path: &str) -> Result<Rotation, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path} could not be read: {e}"))?;
    serde_yaml::from_str(&text).map_err(|e| format!("{path} is not a rotation: {e}"))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{} could not be written: {e}", path.display()))
}

/// What is wrong with a rotation, as an error, if anything is.
fn checked(rotation: &Rotation, path: &str) -> Result<(), String> {
    let problems = rotation.problems();
    if problems.is_empty() { Ok(()) } else { Err(format!("{path} is wrong:\n- {}", problems.join("\n- "))) }
}

/// Who is on-call for the weeks from this one until everyone has been, a shift a line.
fn shifts(rotation: &Rotation, today: &str) -> String {
    rotation
        .coming(today)
        .iter()
        .map(|shift| match &shift.covering {
            Some(covering) => format!("{} to {}  {} (for {covering})\n", shift.start, shift.last, shift.oncall),
            None => format!("{} to {}  {}\n", shift.start, shift.last, shift.oncall),
        })
        .collect()
}

/// Does what is asked, as of `now` (`YYYY-MM-DDTHH:MM:SSZ`), and gives what is to be said of it.
pub fn run(args: &[String], now: &str) -> Result<String, String> {
    if args.first().is_some_and(|command| command == "tasks") {
        return tasks::run(&args[1..], now);
    }
    if args.first().is_some_and(|command| command == "badge") {
        return badge::run(&args[1..], now);
    }
    let today = crusti_sdk::model::day_of(now).ok_or_else(|| format!("\"{now}\" is not a time"))?;
    let args = Args::parse(args)?;
    let (Some(command), Some(path)) = (args.given.first().copied(), args.given.get(1).copied()) else {
        return Err(USAGE.to_string());
    };
    // The options are each of one command, and are not left unsaid of another.
    for (option, given, of) in [
        ("--source", args.source.is_some(), &["publish"][..]),
        ("--substitute", args.substitute.is_some(), &["remove"]),
        ("--dirty", args.dirty, &["remove"]),
        ("--on", args.on.is_some(), &["add", "replace", "remove"]),
    ] {
        if given && !of.contains(&command) {
            return Err(format!("{option} is not an option of {command}\n\n{USAGE}"));
        }
    }
    let mut rotation = read(path)?;
    match command {
        "who" => {
            let on = args.rest(0, 1)?.first().copied().unwrap_or(today);
            if crusti_sdk::model::day_number(on).is_none() {
                return Err(format!("\"{on}\" is not a day"));
            }
            rotation.oncall(on).map(|who| format!("{who}\n")).ok_or_else(|| format!("Nobody is on-call on {on}"))
        }
        "check" => {
            args.rest(0, 0)?;
            checked(&rotation, path).map(|()| String::new())
        }
        "publish" => {
            let directory = Path::new(args.rest(1, 1)?[0]);
            checked(&rotation, path)?;
            // Which the site links to, so it is to somewhere on the web, and nothing else.
            if let Some(source) = args.source.filter(|source| !crate::is_web(source)) {
                return Err(format!("\"{source}\" is not an https URL"));
            }
            rotation.source = args.source.map(String::from);
            let json = serde_json::to_string_pretty(&rotation).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(directory).map_err(|e| format!("{} could not be made: {e}", directory.display()))?;
            write(&directory.join("rotation.json"), &format!("{json}\n"))?;
            write(&directory.join("rotation.ics"), &rotation.ical())?;
            Ok(String::new())
        }
        "add" | "replace" | "remove" => {
            let on = args.on.unwrap_or(today);
            match command {
                "add" => rotation.add_on(args.rest(1, 1)?[0], today, on)?,
                "replace" => {
                    let logins = args.rest(2, 2)?;
                    rotation.replace_on(logins[0], logins[1], today, on)?;
                }
                _ => rotation.remove_on(args.rest(1, 1)?[0], args.substitute, args.dirty, today, on)?,
            }
            checked(&rotation, path)?;
            write(Path::new(path), &to_yaml(&rotation))?;
            Ok(shifts(&rotation, today))
        }
        _ => Err(format!("Unknown command: {command}\n\n{USAGE}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TODAY: &str = "2026-12-09";
    const NOW: &str = "2026-12-09T12:00:00Z";

    /// A rotation as a file of its own, which is removed with what is beside it.
    struct Kept(std::path::PathBuf);

    impl Kept {
        fn new(name: &str, yaml: &str) -> Kept {
            let directory = std::env::temp_dir().join(format!("oncall-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&directory).unwrap();
            std::fs::write(directory.join("rotation.yaml"), yaml).unwrap();
            Kept(directory)
        }

        fn path(&self) -> String {
            self.0.join("rotation.yaml").display().to_string()
        }

        fn run(&self, args: &[&str]) -> Result<String, String> {
            let mut all = vec![args[0].to_string(), self.path()];
            all.extend(args[1..].iter().map(|arg| arg.to_string()));
            run(&all, NOW)
        }
    }

    impl Drop for Kept {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const YAML: &str = "\
# As it is written by hand, with dates which are not quoted.
start_date: 2026-11-29
updated: 2026-12-01
rotation:
- ann
- bob
- cat
overrides:
- start_date: 2026-12-08
  duration_days: 3
  oncall: dan
  reason: bob is away
";

    #[test]
    fn who_is_on_call() {
        let kept = Kept::new("who", YAML);
        assert_eq!(kept.run(&["who"]).unwrap(), "dan\n");
        assert_eq!(kept.run(&["who", "2026-12-12"]).unwrap(), "bob\n");
        assert_eq!(kept.run(&["who", "someday"]).unwrap_err(), "\"someday\" is not a day");
        assert_eq!(kept.run(&["check"]).unwrap(), "");
        assert_eq!(kept.run(&["who", "a", "b"]).unwrap_err(), USAGE);
        assert!(kept.run(&["sing"]).unwrap_err().starts_with("Unknown command: sing"));
        assert!(kept.run(&["who", "--loudly"]).unwrap_err().starts_with("Unknown option: --loudly"));
        assert_eq!(kept.run(&["remove", "ann", "--substitute"]).unwrap_err(), "--substitute needs a value");
        assert_eq!(kept.run(&["remove", "ann", "--substitute", "--dirty"]).unwrap_err(), "--substitute needs a value");
        assert!(kept.run(&["add", "dan", "--dirty"]).unwrap_err().starts_with("--dirty is not an option of add\n"));
        assert!(kept.run(&["who", "--source", "https://example.com"]).unwrap_err().starts_with("--source is not an option of who\n"));
        let out = kept.0.join("out").display().to_string();
        assert_eq!(kept.run(&["publish", &out, "--source", "javascript:alert(1)"]).unwrap_err(), "\"javascript:alert(1)\" is not an https URL");
        assert!(!kept.0.join("out").exists());
        assert_eq!(run(&[], NOW).unwrap_err(), USAGE);
        assert!(run(&["who".into(), "/nowhere/rotation.yaml".into()], NOW).unwrap_err().contains("could not be read"));
    }

    #[test]
    fn what_is_wrong_is_said() {
        let kept = Kept::new("wrong", "start_date: 2026-11-29\nrotation: [ann, ann]\n");
        let said = format!("{} is wrong:\n- ann is in it more than once.", kept.path());
        assert_eq!(kept.run(&["check"]).unwrap_err(), said);
        assert_eq!(kept.run(&["publish", "out"]).unwrap_err(), said);
        let not = Kept::new("not", "rotation: {ann: 1}\n");
        assert!(not.run(&["check"]).unwrap_err().contains("is not a rotation"));
    }

    #[test]
    fn it_is_published() {
        let kept = Kept::new("publish", YAML);
        let out = kept.0.join("out");
        kept.run(&["publish", &out.display().to_string(), "--source", "https://example.com/rotation.yaml"]).unwrap();
        let read: Rotation = serde_json::from_str(&std::fs::read_to_string(out.join("rotation.json")).unwrap()).unwrap();
        assert_eq!(read.source.as_deref(), Some("https://example.com/rotation.yaml"));
        assert_eq!(read.oncall(TODAY), Some("dan"));
        assert_eq!(read.rotation, vec!["ann", "bob", "cat"]);
        let calendar = std::fs::read_to_string(out.join("rotation.ics")).unwrap();
        assert_eq!(calendar, read.ical());
        assert!(calendar.contains("SUMMARY:Envoy on-call (dan)\r\n"));
    }

    #[test]
    fn it_is_changed_and_kept() {
        let kept = Kept::new("change", YAML);
        let said = kept.run(&["add", "eve"]).unwrap();
        assert_eq!(
            said,
            "2026-12-06 to 2026-12-07  bob\n2026-12-08 to 2026-12-10  dan (for bob)\n2026-12-11 to 2026-12-12  bob\n\
             2026-12-13 to 2026-12-19  cat\n2026-12-20 to 2026-12-26  ann\n2026-12-27 to 2027-01-02  eve\n\
             2027-01-03 to 2027-01-09  bob\n"
        );
        let written = std::fs::read_to_string(kept.path()).unwrap();
        assert!(written.starts_with(HEADER));
        assert!(written.ends_with(
            "\nstart_date: 2026-12-06\nupdated: 2026-12-09\nrotation:\n- bob\n- cat\n- ann\n- eve\noverrides:\n\
             - start_date: 2026-12-08\n  duration_days: 3\n  oncall: dan\n  reason: \"bob is away\"\n"
        ));
        kept.run(&["replace", "cat", "fay"]).unwrap();
        assert!(kept.run(&["remove", "ann"]).unwrap_err().starts_with("ann is on-call in 2 weeks"));
        kept.run(&["remove", "ann", "--substitute", "gus"]).unwrap();
        assert_eq!(kept.run(&["who", "2026-12-20"]).unwrap(), "gus\n");
        kept.run(&["remove", "eve", "--dirty"]).unwrap();
        assert_eq!(read(&kept.path()).unwrap().rotation, vec!["bob", "fay"]);
        assert_eq!(kept.run(&["add", "bob"]).unwrap_err(), "bob is in the rotation already");
    }

    #[test]
    fn it_is_changed_ahead_with_a_day() {
        let kept = Kept::new("ahead", YAML);
        assert_eq!(kept.run(&["add", "eve", "--on", "2026-12-28"]).unwrap_err(), "2026-12-28 is not the first day of a week of the rotation, which the next is on 2027-01-03");
        assert!(kept.run(&["who", "--on", "2026-12-27"]).unwrap_err().starts_with("--on is not an option of who\n"));
        // Eve is last from 2026-12-27, as bob has it, and until then it is as it was.
        kept.run(&["add", "eve", "--on", "2026-12-27"]).unwrap();
        let rotation = read(&kept.path()).unwrap();
        assert_eq!(rotation.updated, "2026-12-09");
        assert_eq!(rotation.oncall("2026-12-20"), Some("ann"));
        assert_eq!(kept.run(&["who", "2027-01-17"]).unwrap(), "eve\n");
    }

    #[test]
    fn what_is_written_is_read_as_it_was() {
        let rotation = Rotation {
            start_date: "2026-11-29".into(),
            updated: "2026-12-01".into(),
            rotation: vec!["ann".into(), "no".into(), "123".into(), "a b: c".into()],
            overrides: vec![crate::Override {
                start_date: "2026-12-08".into(),
                duration_days: 3,
                oncall: "dan".into(),
                reason: Some("says \"away\": # not a comment\\".into()),
            }],
            source: None,
        };
        let yaml = to_yaml(&rotation);
        assert!(yaml.contains("- ann\n- \"no\"\n- \"123\"\n- \"a b: c\"\n"));
        assert_eq!(serde_yaml::from_str::<Rotation>(&yaml).unwrap(), rotation);
    }
}
