//! The site's icon, which says, with a dot at its bottom right, whether CI of the branch in view
//! is passing (green) or failing (red), as its `status` badge says, so that it can be seen from
//! the tab.

/// The icon, as served beside the site.
const ICON: &str = include_str!("../envoy.svg");
/// How big it is drawn, in which the dot is placed.
const SIZE: u32 = 64;
const PASSING: &str = "#2da44e";
const FAILING: &str = "#cf222e";
/// Around the dot, thinly, so that it can be told apart from the icon, and from the tab, light or
/// dark, without hiding more of the icon.
const RING: &str = "#d0d7de";

/// The colour of the dot for what the `status` badge says, if it says one or the other.
fn dot(status: &str) -> Option<&'static str> {
    match status {
        "passing" => Some(PASSING),
        "failing" => Some(FAILING),
        _ => None,
    }
}

/// The icon, as SVG, with a dot for what the `status` badge says, if it says one or the other, and
/// otherwise as it is.
pub fn icon(status: Option<&str>) -> String {
    // The icon is wider than it is high, so drawn at the top, it leaves room below it for the dot.
    let icon = ICON
        .trim()
        .replacen("<svg ", &format!(r#"<svg x="0" y="0" width="{SIZE}" height="{SIZE}" preserveAspectRatio="xMidYMin meet" "#), 1);
    let dot = status.and_then(dot).map_or_else(String::new, |fill| {
        format!(r#"<circle cx="52" cy="52" r="11" fill="{fill}" stroke="{RING}" stroke-width="0.5"/>"#)
    });
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIZE} {SIZE}">{icon}{dot}</svg>"#)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dot_says_whether_it_is_passing() {
        assert!(icon(Some("passing")).contains(&format!(r#"fill="{PASSING}""#)));
        assert!(icon(Some("failing")).contains(&format!(r#"fill="{FAILING}""#)));
        for status in [None, Some("unknown")] {
            let plain = icon(status);
            assert!(!plain.contains("<circle"));
            assert!(plain.contains(r#"<svg x="0" y="0" width="64" height="64" preserveAspectRatio="xMidYMin meet" "#));
        }
        // The icon is drawn whole, inside it.
        let drawn = icon(Some("passing"));
        assert!(drawn.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">"#));
        assert_eq!(drawn.matches("<svg").count(), 2);
        assert!(drawn.ends_with("</svg>"));
    }
}
