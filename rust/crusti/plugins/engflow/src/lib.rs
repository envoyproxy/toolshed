//! EngFlow is where the tests of some runs are run, and where their logs are. This plugin marks
//! a link to a log that is on EngFlow, where the tests that failed are shown. It has no data
//! and no page: all it does is answer a request of JUnit's.
//!
//! It is built on its own, as a wasm file the site loads, against the SDK only.

use crusti_sdk::abi::Plugin;
use crusti_sdk::view::Icon;
use serde_json::Value;

/// JUnit's request for what to mark the link to a log with. Its arguments are the `log`.
const LOG_MARK: &str = "junit/log-mark";

/// The plugin. It does nothing without JUnit, but loads without it.
pub static PLUGIN: Plugin = Plugin { wants: &["junit"], answers: &[(LOG_MARK, log_mark)], ..Plugin::named("engflow") };

crusti_sdk::export!(PLUGIN);

/// Its mark, for a log that is on it.
fn log_mark(args: &Value) -> Option<Value> {
    args["log"].as_str().filter(|log| on_engflow(log)).and_then(|_| serde_json::to_value(mark()).ok())
}

/// The `d` of its mark, as it has it for pinned tabs.
const MARK: &str = "M104 156c-.4.3-2.8 8.4-5.4 18-2.5 9.6-6.1 23-7.9 29.7-2.2 7.8-3 12.3-2.3 12.4 3.1.4 246.4.4 247.9.1.9-.2 1.7-1 1.7-1.7 0-.8 1.6-7.3 3.6-14.7 1.9-7.3 3.7-14 3.9-14.8.2-.8 1.3-5.1 2.4-9.5 1.2-4.4 2.3-8.7 2.6-9.6.2-.9.8-3.4 1.4-5.5.6-2.1.8-4 .6-4.3-.7-.6-247.5-.7-248.5-.1zM451 158c-.6.4-8.8 29.1-10.5 37-.5 2.1-17.2 64.3-18.9 70.5-.8 2.7-8.5 31.3-17.1 63.5-8.6 32.2-17.4 65.2-19.7 73.5-2.2 8.2-4.1 15.7-4.3 16.5-.2.8-1 4-1.9 7.1-.9 3.1-1.8 6.5-2.1 7.5-.6 2.7-10.3 39.2-11.5 43.4-3.8 12.8-17.8 66.6-17.4 66.9.5.5 245.1.8 247.6.3.9-.2 2-1.8 2.4-3.6.3-1.7 2.8-11.3 5.5-21.3 2.8-10 5.2-19 5.4-20 .2-1 1.1-4.4 2-7.7.9-3.2 1.4-6.3 1.2-7-.3-.8-24.4-1.1-91.7-1.1-50.1 0-91.4-.3-91.6-.6-.2-.3 2.2-9.8 5.2-21 7.8-28.8 17.5-65.1 17.9-66.9.2-.8 1.5-5.8 3-11.1l2.7-9.6h75.9c41.8 0 76.2-.2 76.4-.5.4-.4 16.5-59.3 16.5-60.2 0-.1-33.6 0-74.7 0-41.2.1-75.5 0-76.4-.2-1.5-.4-1.6-.9-.2-5.2.7-2.6 4.5-16.6 8.4-31.2 5.9-22.2 13.6-50.7 15.5-57.1.4-1.5 8.7-1.6 91.2-1.7 49.9 0 91.5-.1 92.4-.1 1.1-.1 2-1.2 2.4-2.9.3-1.5 2.1-8.3 4-15.2 1.9-6.9 4.3-15.9 5.4-20 1.2-4.1 2.3-8.4 2.5-9.5.2-1.1 1.1-4.4 1.9-7.3.8-2.8 1.3-5.3 1.3-5.3-.6-.4-248-.3-248.7.1zM157.5 314c-1.1 1.9-15.7 59.2-15.2 59.7.4.3 34.5.6 75.9.6h75.3l1.7-5.1c1-2.8 2-6.1 2.2-7.4.3-1.3 3.2-12.4 6.6-24.8 3.3-12.3 6-22.7 6-23 0-.6-152.1-.7-152.5 0zM16 484.6c0 .6-1.7 7.4-3.8 15C5 525.3.7 541.5.6 542.9c-.1 1.2 17.9 1.4 123.2 1.5 67.9.1 123.7-.1 124.2-.4.4-.3 4.4-13.4 8.9-29.3 4.5-15.8 8.4-29.3 8.6-30 .4-.9-25.4-1.2-124.5-1.2-91.1 0-125 .3-125 1.1z";

/// Its mark.
pub fn mark() -> Icon {
    Icon { view_box: "0 120 700 460".into(), width: 16, height: 11, paths: vec![MARK.into()] }
}

/// Whether a log is on EngFlow, as it is marked if it is: by the host of the link to it.
pub fn on_engflow(log: &str) -> bool {
    // Of its authority, up to where its path is, as a browser has it, the host, after who it
    // is as and before its port.
    let authority = log.strip_prefix("https://").and_then(|rest| rest.split(['/', '?', '#', '\\']).next()).unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let host = host.split(':').next().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
    host == "engflow.com" || host.ends_with(".engflow.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_answers_what_junit_asks_of_a_log() {
        let on = "https://envoy.cluster.engflow.com/invocations/default/abc";
        assert_eq!(crusti_junit::log_mark(on), None);
        // As the core does it: what a plugin asks goes to whichever plugins answer.
        crusti_sdk::ask::host(crusti::ask::nth);
        crusti::ask::answer(crusti_junit::LOG_MARK, |args| PLUGIN.ask(crusti_junit::LOG_MARK, args));
        assert_eq!(crusti_junit::log_mark(on), Some(mark()));
        assert_eq!(crusti_junit::log_mark("https://logs.example/1"), None);
        assert_eq!(LOG_MARK, crusti_junit::LOG_MARK);
    }

    #[test]
    fn logs_on_it_are_marked() {
        let on = "https://envoy.cluster.engflow.com/invocations/default/abc";
        let marked = PLUGIN.ask(LOG_MARK, &serde_json::json!({ "log": on })).unwrap();
        assert_eq!(serde_json::from_value::<Icon>(marked).unwrap(), mark());
        assert_eq!(PLUGIN.ask(LOG_MARK, &serde_json::json!({ "log": "https://logs.example/1" })), None);
        assert_eq!(PLUGIN.ask(LOG_MARK, &serde_json::json!({})), None);
        assert_eq!(PLUGIN.manifest().answers, vec![LOG_MARK.to_string()]);
    }

    #[test]
    fn engflow_logs_are_known() {
        assert!(on_engflow("https://envoy.cluster.engflow.com/invocations/default/abc?testReportRun=1"));
        assert!(on_engflow("https://engflow.com/x"));
        assert!(on_engflow("https://user:pw@X.EngFlow.com.:443/1"));
        for not in [
            "https://logs.example/1",
            "https://notengflow.com/1",
            "https://engflow.com.example/1",
            "http://envoy.cluster.engflow.com/1",
            "https://engflow.com:x@evil.example/",
            "https://evil.example\\.engflow.com/",
        ] {
            assert!(!on_engflow(not), "{not}");
        }
    }
}
