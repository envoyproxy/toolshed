//! Draws who is on-call as an SVG image. It looks like the badge in the site's header, and is
//! for pages that can only show an image, such as a README.

use crate::Status;
use crusti_sdk::chart::escape;

/// The size of the text, in pixels, and the height of the badge.
const FONT: f64 = 13.6;
const HEIGHT: f64 = 22.0;
/// The space inside each end of the badge, and the width of the picture.
const PAD: f64 = 7.0;
const AVATAR: f64 = 17.0;
/// The space between the label and what is after it, and between the picture and the name.
const AFTER_LABEL: f64 = 8.0;
const AFTER_PICTURE: f64 = 5.0;

/// Estimates the width of bold text in pixels. Readers have different fonts, so the image
/// stretches or squeezes the text to this width and the badge keeps one size.
fn width(text: &str) -> f64 {
    let ems: f64 = text
        .chars()
        .map(|c| match c {
            'i' | 'j' | 'l' | 'I' | '.' | ',' | ':' | '\'' | '|' | '!' => 0.3,
            'f' | 't' | 'r' | '-' | ' ' => 0.42,
            'm' | 'w' | 'M' | 'W' => 0.95,
            c if c.is_ascii_uppercase() => 0.72,
            _ => 0.64,
        })
        .sum();
    (ems * FONT).ceil()
}

/// Returns whether the bytes are a PNG, JPEG or GIF: the pictures a badge can hold.
pub fn is_picture(image: &[u8]) -> bool {
    mime(image).is_some()
}

/// The first bytes of a PNG, and its last: the chunk that ends it.
const PNG_START: &[u8] = &[0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
const PNG_END: &[u8] = &[0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82];

/// Returns the image type of the bytes, or None if a badge cannot hold them. It checks the end
/// of the image as well as the start, so a download that was cut short is not a picture.
fn mime(image: &[u8]) -> Option<&'static str> {
    let whole = |start: &[u8], end: &[u8]| image.len() >= start.len() + end.len() && image.starts_with(start) && image.ends_with(end);
    if whole(PNG_START, PNG_END) {
        Some("image/png")
    } else if whole(&[0xff, 0xd8, 0xff], &[0xff, 0xd9]) {
        Some("image/jpeg")
    } else if whole(b"GIF87a", b";") || whole(b"GIF89a", b";") {
        Some("image/gif")
    } else {
        None
    }
}

/// The smallest thing that passes for a PNG, for tests.
#[cfg(test)]
pub fn png() -> Vec<u8> {
    [PNG_START, PNG_END].concat()
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (at, byte)| n | u32::from(*byte) << (16 - 8 * at));
        for at in 0..4 {
            let sextet = ALPHABET[(n >> (18 - 6 * at) & 63) as usize] as char;
            out.push(if at <= chunk.len() { sextet } else { '=' });
        }
    }
    out
}

/// Draws the badge: "on-call" in the status colour, then the person's picture and name. The
/// badge uses the site's colours and follows the light or dark theme of the reader's system. Fails if the
/// picture is not a PNG, JPEG or GIF. `at` is when the status was worked out. The title says
/// it, because the image keeps its colour if whatever makes it stops.
pub fn svg(who: Option<&str>, status: Option<Status>, avatar: Option<&[u8]>, at: Option<&str>) -> Result<String, String> {
    let label = "on-call";
    let name = who.unwrap_or("nobody");
    let picture = match avatar.filter(|_| who.is_some()) {
        Some(image) => Some((mime(image).ok_or("The picture is not a PNG, JPEG or GIF")?, base64(image))),
        None => None,
    };
    let (class, said) = match status {
        Some(status) => (status.text_class(), format!(": {}", status.oncall_said())),
        None => ("text", String::new()),
    };
    let at_label = PAD;
    let at_picture = at_label + width(label) + AFTER_LABEL;
    let at_name = at_picture + if picture.is_some() { AVATAR + AFTER_PICTURE } else { 0.0 };
    let total = at_name + width(name) + PAD;
    let (middle, baseline) = (HEIGHT / 2.0, 15.5);
    let picture = picture.map_or_else(String::new, |(mime, data)| {
        let (centre, radius) = (at_picture + AVATAR / 2.0, AVATAR / 2.0);
        format!(
            r#"<clipPath id="a"><circle cx="{centre}" cy="{middle}" r="{radius}"/></clipPath><image href="data:{mime};base64,{data}" x="{at_picture}" y="{}" width="{AVATAR}" height="{AVATAR}" clip-path="url(#a)"/>"#,
            middle - radius
        )
    });
    let (name_class, name) = (if who.is_some() { "text" } else { "muted" }, escape(name));
    let at = at.map_or_else(String::new, |at| format!(" (at {at})"));
    let title = escape(&format!("On-call: {}{said}{at}", who.unwrap_or("nobody")));
    Ok(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{total}" height="{HEIGHT}" viewBox="0 0 {total} {HEIGHT}" role="img" aria-label="{title}"><title>{title}</title><style>.bg{{fill:#f3f4f5}}.text{{fill:#1d2125}}.muted{{fill:#6b737b}}.clear{{fill:#2f7d40}}.soon{{fill:#8a5d12}}.overdue{{fill:#b3443c}}@media(prefers-color-scheme:dark){{.bg{{fill:#22272b}}.text{{fill:#e4e6e8}}.muted{{fill:#9aa1a8}}.clear{{fill:#6cc47c}}.soon{{fill:#e0ad55}}.overdue{{fill:#f0857d}}}}text{{font:700 {FONT}px system-ui,-apple-system,"Segoe UI",Helvetica,Arial,sans-serif}}</style><rect class="bg" width="{total}" height="{HEIGHT}" rx="4"/><text class="{class}" x="{at_label}" y="{baseline}" textLength="{}" lengthAdjust="spacingAndGlyphs">{label}</text>{picture}<text class="{name_class}" x="{at_name}" y="{baseline}" textLength="{}" lengthAdjust="spacingAndGlyphs">{name}</text></svg>
"#,
        width(label),
        width(who.unwrap_or("nobody")),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_padded() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(&[0xfb, 0xff]), "+/8=");
    }

    #[test]
    fn the_label_is_in_the_colour_of_how_it_is_going() {
        let badge = svg(Some("alice"), Some(Status::Soon), None, None).unwrap();
        assert!(badge.contains(r#"<text class="soon" x="7""#), "{badge}");
        assert!(badge.contains(">alice</text>"));
        assert!(badge.contains("<title>On-call: alice: something is due soon</title>"));
        assert!(!badge.contains("<image"));
        // The title says when the badge was made, because an image cannot go out of date itself.
        let badge = svg(Some("alice"), Some(Status::Soon), None, Some("2026-12-09T12:00:00Z")).unwrap();
        assert!(badge.contains("<title>On-call: alice: something is due soon (at 2026-12-09T12:00:00Z)</title>"), "{badge}");
        // The label uses the text colour until the status is known.
        assert!(svg(Some("alice"), None, None, None).unwrap().contains(r#"<text class="text" x="7""#));
        assert!(svg(Some("alice"), Some(Status::Overdue), None, None).unwrap().contains(r#"class="overdue""#));
    }

    #[test]
    fn a_picture_is_held_in_it_and_makes_it_wider() {
        let png = png();
        let plain = svg(Some("alice"), Some(Status::Clear), None, None).unwrap();
        let pictured = svg(Some("alice"), Some(Status::Clear), Some(&png), None).unwrap();
        assert!(pictured.contains(&format!("data:image/png;base64,{}", base64(&png))));
        let wide = |badge: &str| badge.split("width=\"").nth(1).and_then(|rest| rest.split('"').next()).and_then(|width| width.parse::<f64>().ok()).unwrap();
        assert_eq!(wide(&pictured), wide(&plain) + AVATAR + AFTER_PICTURE);
        assert!(wide(&svg(Some("a-much-longer-login"), None, None, None).unwrap()) > wide(&plain));
        assert_eq!(svg(Some("alice"), None, Some(b"<svg/>"), None), Err("The picture is not a PNG, JPEG or GIF".into()));
    }

    #[test]
    fn a_picture_is_whole() {
        assert_eq!(mime(&png()), Some("image/png"));
        assert_eq!(mime(&[0xff, 0xd8, 0xff, 0xe0, 1, 2, 0xff, 0xd9]), Some("image/jpeg"));
        assert_eq!(mime(b"GIF89a...;"), Some("image/gif"));
        // One that was cut short is not a picture.
        for cut in [&png()[..12], &[0x89, b'P', b'N', b'G'], &[0xff, 0xd8, 0xff, 0xe0, 1, 2], b"GIF89a...", b"GIF8"] {
            assert_eq!(mime(cut), None, "{cut:?}");
        }
    }

    #[test]
    fn nobody_has_no_picture_and_a_name_is_escaped() {
        let badge = svg(None, None, Some(&png()), None).unwrap();
        assert!(badge.contains(r#"class="muted""#) && badge.contains(">nobody</text>") && !badge.contains("<image"));
        assert!(svg(Some("<b>&"), None, None, None).unwrap().contains(">&lt;b&gt;&amp;</text>"));
    }
}
