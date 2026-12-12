//! The site's icon, which says, with a dot at its bottom right, whether CI of the branch in view
//! is passing (green) or failing (red), as its `status` badge says, so that it can be seen from
//! the tab.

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

/// Whether a logo's text is SVG, so that `icon` can draw it.
pub fn is_svg(logo: &str) -> bool {
    logo.contains("<svg") && logo.contains("</svg>")
}

/// Percent-encodes text for a `data:` URL inside an XML attribute.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 2);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Builds the tab icon as SVG from the site's `logo`, which must be SVG. The icon has a dot
/// when the `status` badge says passing or failing. The logo is embedded as an image, so its
/// own markup is never edited.
pub fn icon(logo: &str, status: Option<&str>) -> String {
    // The logo is drawn at the top. A logo that is wider than it is high leaves room below
    // for the dot.
    let icon = format!(
        r#"<image x="0" y="0" width="{SIZE}" height="{SIZE}" preserveAspectRatio="xMidYMin meet" href="data:image/svg+xml,{}"/>"#,
        encoded(logo.trim())
    );
    let dot = status.and_then(dot).map_or_else(String::new, |fill| {
        format!(r#"<circle cx="52" cy="52" r="11" fill="{fill}" stroke="{RING}" stroke-width="0.5"/>"#)
    });
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {SIZE} {SIZE}">{icon}{dot}</svg>"#)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOGO: &str = "<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 4 3\"><path d=\"M0 0h4v3z\"/></svg>\n";

    #[test]
    fn the_dot_says_whether_it_is_passing() {
        assert!(icon(LOGO, Some("passing")).contains(&format!(r#"fill="{PASSING}""#)));
        assert!(icon(LOGO, Some("failing")).contains(&format!(r#"fill="{FAILING}""#)));
        for status in [None, Some("unknown")] {
            assert!(!icon(LOGO, status).contains("<circle"));
        }
    }

    #[test]
    fn any_svg_logo_is_embedded_whole() {
        // A logo with its own size attributes and a root tag split over lines.
        let sized = "<!-- made by a tool -->\n<svg\n   xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"100\" viewBox=\"0 0 2 1\"><svg x=\"0\"/></svg>";
        assert!(is_svg(LOGO) && is_svg(sized) && !is_svg("PNG"));
        let drawn = icon(sized, Some("passing"));
        assert!(drawn.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><image x="0" y="0" width="64" height="64" preserveAspectRatio="xMidYMin meet" href="data:image/svg+xml,%3C%21--"#));
        assert!(drawn.ends_with("</svg>"));
        // Nothing of the logo is left as markup: the icon has one root, one image and one dot.
        assert_eq!((drawn.matches("<svg").count(), drawn.matches('<').count()), (1, 4));
        assert!(drawn.contains("width%3D%22200%22"));
    }
}
