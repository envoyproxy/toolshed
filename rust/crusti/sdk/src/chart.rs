//! Charts, as SVG, which the pages put in as they are.

use std::fmt::Write;

pub use crate::view::{Mark, Point};

/// Where to put the name of each mark, given the height of each mark. Each name goes as near
/// to its mark as it can while staying `gap` from the others and between `low` and `high`.
fn spread(at: &[f64], gap: f64, low: f64, high: f64) -> Vec<f64> {
    let mut order: Vec<usize> = (0..at.len()).collect();
    order.sort_by(|a, b| at[*a].total_cmp(&at[*b]));
    let mut placed: Vec<f64> = order.iter().map(|i| at[*i].clamp(low, high)).collect();
    for i in 1..placed.len() {
        placed[i] = placed[i].max(placed[i - 1] + gap);
    }
    // Names pushed past the bottom move back up.
    let last = placed.len().saturating_sub(1);
    if placed.last().is_some_and(|y| *y > high) {
        placed[last] = high;
        for i in (0..last).rev() {
            placed[i] = placed[i].min(placed[i + 1] - gap);
        }
    }
    // If there are more names than fit, they stay inside and overlap.
    for y in &mut placed {
        *y = y.clamp(low, high);
    }
    let mut out = vec![0.0; at.len()];
    for (slot, i) in order.into_iter().enumerate() {
        out[i] = placed[slot];
    }
    out
}

/// About how wide a character of a mark's name is, in the chart's units.
const NAME_WIDTH: f64 = 6.2;

/// What a point is hovered and clicked on as.
fn hit(point: &Point, x: f64, y: f64, width: f64, height: f64) -> String {
    let rect = format!(
        r#"<rect class="hit" x="{x:.1}" y="{y:.1}" width="{width:.1}" height="{height:.1}"><title>{}</title></rect>"#,
        escape(&point.tip)
    );
    match &point.href {
        Some(href) => format!(r#"<a href="{}">{rect}</a>"#, escape(href)),
        None => rect,
    }
}

pub fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A line of percentages, from 0 to 100, with labels along the bottom at the points they are
/// given for. `marks` are the rates to compare it with, drawn across it. It breaks where there
/// is no value. `name` is what it is, and is read out with the names of the marks.
pub fn line(name: &str, points: &[Point], labels: &[(usize, String)], marks: &[Mark]) -> String {
    // As wide as the page, so that it is drawn at about its own size there. If there are
    // marks, there is room at the right end for their names.
    let right = if marks.is_empty() { 8.0 } else { 150.0 };
    let (width, height, left, top, bottom) = (1150.0, 220.0, 40.0, 8.0, 22.0);
    let step = (width - left - right) / points.len().max(1) as f64;
    let x = |i: usize| left + step * (i as f64 + 0.5);
    let y = |value: f64| top + (height - top - bottom) * (1.0 - value.clamp(0.0, 100.0) / 100.0);
    // The names of the marks are read out too, as an image's contents are not.
    let said = match marks.iter().map(|mark| mark.name.as_str()).collect::<Vec<_>>().join(", ") {
        names if names.is_empty() => name.to_string(),
        names => format!("{name}; {names}"),
    };
    let mut svg = format!(
        r#"<svg class="line" viewBox="0 0 {width} {height}" role="img" aria-label="{}">"#,
        escape(&said)
    );
    for grid in [0.0, 25.0, 50.0, 75.0, 100.0] {
        let at = y(grid);
        let _ = write!(
            svg,
            r#"<line class="grid{base}" x1="{left}" x2="{x2}" y1="{at:.1}" y2="{at:.1}"/><text class="axis" x="{tx}" y="{ty:.1}" text-anchor="end">{grid}%</text>"#,
            base = if grid == 0.0 { " base" } else { "" },
            x2 = width - right,
            tx = left - 6.0,
            ty = at + 4.0,
        );
    }
    for (i, label) in labels {
        let _ = write!(
            svg,
            r#"<text class="axis" x="{:.1}" y="{}" text-anchor="middle">{}</text>"#,
            x(*i),
            height - 6.0,
            escape(label)
        );
    }
    // The marks are drawn before the line, so the line is on top where they cross.
    let at: Vec<f64> = marks.iter().map(|mark| y(mark.value)).collect();
    let named = spread(&at, 13.0, top + 4.0, height - bottom - 4.0);
    for (i, (mark, named)) in marks.iter().zip(named).enumerate() {
        // A mark at the same height as an earlier one has no line of its own, because their
        // dashes would run together. It still has its key and its name.
        let across = match at[..i].iter().any(|other| (other - at[i]).abs() < 0.5) {
            true => String::new(),
            false => format!(r#"<line x1="{left}" x2="{}" y1="{y:.1}" y2="{y:.1}"/>"#, width - right, y = at[i]),
        };
        let _ = write!(
            svg,
            // A short key line and then the name. The key shows which mark a name belongs to
            // when the names have been moved apart.
            r#"<g class="compare {class}">{across}<line class="key" x1="{kx}" x2="{kx2}" y1="{named:.1}" y2="{named:.1}"/><text x="{tx}" y="{ty:.1}"{fit}>{name}</text></g>"#,
            class = escape(&mark.class),
            name = escape(&mark.name),
            // A name too long for the room at the right is squeezed into it, not cut off.
            fit = if mark.name.chars().count() as f64 * NAME_WIDTH > right - 34.0 { format!(r#" textLength="{}" lengthAdjust="spacingAndGlyphs""#, right - 34.0) } else { String::new() },
            kx = width - right + 6.0,
            kx2 = width - right + 26.0,
            tx = width - right + 30.0,
            ty = named + 4.0,
        );
    }
    let mut path = String::new();
    let mut joined = false;
    for (i, point) in points.iter().enumerate() {
        match point.value {
            Some(value) => {
                let _ = write!(path, "{}{:.1},{:.1} ", if joined { "L" } else { "M" }, x(i), y(value));
                joined = true;
            }
            None => joined = false,
        }
    }
    let _ = write!(svg, r#"<path d="{}"/>"#, path.trim_end());
    for (i, point) in points.iter().enumerate() {
        if let Some(value) = point.value {
            let _ = write!(svg, r#"<circle cx="{:.1}" cy="{:.1}" r="3.5"/>"#, x(i), y(value));
        }
    }
    for (i, point) in points.iter().enumerate() {
        svg.push_str(&hit(point, x(i) - step / 2.0, top, step, height - top - bottom));
    }
    svg.push_str("</svg>");
    svg
}

/// The top of a scale which bars that are to be compared share: as high as all but the highest
/// twentieth of the values, so that a few weeks do not flatten the rest, and at least 1%.
pub fn scale<'a>(values: impl IntoIterator<Item = &'a Point>) -> f64 {
    let mut values: Vec<f64> = values.into_iter().filter_map(|p| p.value).filter(|v| *v > 0.0).collect();
    if values.is_empty() {
        return 1.0;
    }
    values.sort_by(f64::total_cmp);
    let at = ((values.len() as f64 * 0.95).ceil() as usize).clamp(1, values.len()) - 1;
    values[at].max(1.0)
}

/// Bars of percentages from 0 to `max`, which charts that are to be compared share. Those over
/// it reach the top, and are marked so. `name` is what it is, as it is read out.
pub fn bars(name: &str, points: &[Point], max: f64) -> String {
    let (step, bar, height) = (6.0, 4.0, 28.0);
    let width = step * points.len() as f64;
    // Stretched to the width of wherever it is: bars have no text or circles to distort.
    let mut svg = format!(
        r#"<svg class="bars" viewBox="0 0 {width} {height}" preserveAspectRatio="none" role="img" aria-label="{}">"#,
        escape(name)
    );
    let _ = write!(
        svg,
        r#"<line class="grid" x1="0" x2="{width}" y1="{height}" y2="{height}" vector-effect="non-scaling-stroke"/>"#
    );
    for (i, point) in points.iter().enumerate() {
        let x = step * i as f64;
        if let Some(value) = point.value.filter(|v| *v > 0.0 && max > 0.0) {
            let tall = ((value / max).min(1.0) * (height - 1.0)).max(1.5);
            let class = if value > max { "bar over" } else { "bar" };
            // Deeper as it is higher, as the lists of what failed are shaded.
            let opacity = 0.35 + 0.65 * crate::model::depth(value, max);
            let _ = write!(
                svg,
                r#"<rect class="{class}" x="{x:.1}" y="{:.1}" width="{bar}" height="{tall:.1}" rx="1" fill-opacity="{opacity:.2}"/>"#,
                height - tall
            );
        }
        svg.push_str(&hit(point, x, 0.0, step, height));
    }
    svg.push_str("</svg>");
    svg
}

/// Columns of counts, from 0 to the most there are, as wide as the page and with labels along
/// the bottom at the points they are given for, as the line has. `name` is what it is, as it is
/// read out.
pub fn columns(name: &str, points: &[Point], labels: &[(usize, String)]) -> String {
    let (width, height, left, right, top, bottom) = (1150.0, 120.0, 40.0, 8.0, 8.0, 22.0);
    let most = points.iter().filter_map(|p| p.value).fold(0.0_f64, f64::max).max(1.0).ceil();
    let step = (width - left - right) / points.len().max(1) as f64;
    let bar = (step * 0.6).min(14.0);
    let y = |value: f64| top + (height - top - bottom) * (1.0 - value.clamp(0.0, most) / most);
    let mut svg = format!(
        r#"<svg class="columns" viewBox="0 0 {width} {height}" role="img" aria-label="{}">"#,
        escape(name)
    );
    for (grid, text) in [(0.0, "0".to_string()), (most, format!("{most}"))] {
        let at = y(grid);
        let _ = write!(
            svg,
            r#"<line class="grid{base}" x1="{left}" x2="{x2}" y1="{at:.1}" y2="{at:.1}"/><text class="axis" x="{tx}" y="{ty:.1}" text-anchor="end">{text}</text>"#,
            base = if grid == 0.0 { " base" } else { "" },
            x2 = width - right,
            tx = left - 6.0,
            ty = at + 4.0,
        );
    }
    for (i, label) in labels {
        let _ = write!(
            svg,
            r#"<text class="axis" x="{:.1}" y="{}" text-anchor="middle">{}</text>"#,
            left + step * (*i as f64 + 0.5),
            height - 6.0,
            escape(label)
        );
    }
    for (i, point) in points.iter().enumerate() {
        let x = left + step * i as f64;
        if let Some(value) = point.value.filter(|v| *v > 0.0) {
            let _ = write!(
                svg,
                r#"<rect class="bar" x="{:.1}" y="{:.1}" width="{bar:.1}" height="{:.1}" rx="2"/>"#,
                x + (step - bar) / 2.0,
                y(value),
                y(0.0) - y(value)
            );
        }
        svg.push_str(&hit(point, x, top, step, height - top - bottom));
    }
    svg.push_str("</svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(value: Option<f64>) -> Point {
        Point { value, tip: "a < b".into(), href: None }
    }

    #[test]
    fn points_link_where_they_go() {
        let linked = Point { value: Some(1.0), tip: "t".into(), href: Some("#/2026-11/main?a=1&b=2".into()) };
        let svg = bars("A & b", &[linked, point(Some(1.0))], 1.0);
        assert_eq!(svg.matches(r##"<a href="#/2026-11/main?a=1&amp;b=2"><rect class="hit""##).count(), 1);
        assert_eq!(svg.matches("<a ").count(), 1);
        assert!(svg.contains(r#"aria-label="A &amp; b""#));
    }

    #[test]
    fn columns_go_up_to_the_most() {
        let svg = columns("x", &[point(Some(2.0)), point(None), point(Some(1.0)), point(Some(0.0))], &[(0, "Jan".into())]);
        assert_eq!(svg.matches(r#"<rect class="bar""#).count(), 2);
        assert!(svg.contains(">2</text>") && svg.contains(">Jan</text>"));
        assert!(svg.contains(r#"width="14.0""#));
    }

    #[test]
    fn lines_break_where_there_is_nothing() {
        let svg = line("x", &[point(Some(100.0)), point(Some(50.0)), point(None), point(Some(0.0))], &[], &[]);
        let path = svg.split(r#"<path d=""#).nth(1).unwrap().split('"').next().unwrap();
        assert_eq!(path.matches('M').count(), 2);
        assert_eq!(path.matches('L').count(), 1);
        assert_eq!(svg.matches("<circle").count(), 3);
        assert_eq!(svg.matches("<title>a &lt; b</title>").count(), 4);
    }

    #[test]
    fn lines_are_marked_with_what_they_are_compared_with() {
        let mark = |name: &str, value| Mark { name: name.into(), value, class: "week".into() };
        let svg = line("x", &[point(Some(50.0))], &[], &[mark("last week 80%", 80.0), mark("a < b", 79.0)]);
        assert_eq!(svg.matches(r#"<g class="compare week">"#).count(), 2);
        assert!(svg.contains(r#"aria-label="x; last week 80%, a &lt; b""#));
        assert!(svg.contains(">last week 80%</text>") && svg.contains(">a &lt; b</text>"));
        // Before the line, so under it.
        assert!(svg.find("<g class=\"compare").unwrap() < svg.find("<path").unwrap());
        assert!(!line("x", &[point(Some(50.0))], &[], &[]).contains("compare"));
        // Marks at the same height share one line across. Each keeps its key and its name.
        let same = line("x", &[], &[], &[mark("a 80%", 80.0), mark("b 80%", 80.0), mark("c 10%", 10.0)]);
        assert_eq!(same.matches(r#"<g class="compare week">"#).count(), 3);
        assert_eq!(same.matches(r#"<line class="key""#).count(), 3);
        assert_eq!(same.matches("<line x1=").count(), 2);
        assert!(same.contains(">a 80%</text>") && same.contains(">b 80%</text>"));
        // A class is escaped, as everything else written is.
        let odd = Mark { name: "n".into(), value: 1.0, class: "\"><b".into() };
        assert!(line("x", &[], &[], &[odd]).contains(r#"class="compare &quot;&gt;&lt;b""#));
        // A long name is squeezed into the room there is. A short one is drawn as it is.
        let long = Mark { name: "the median of the last quarter 87.5%".into(), value: 50.0, class: String::new() };
        assert!(line("x", &[], &[], &[long]).contains(r#"textLength="116" lengthAdjust="spacingAndGlyphs""#));
        assert!(!line("x", &[], &[], &[mark("last month 99.9%", 50.0)]).contains("textLength"));
    }

    #[test]
    fn names_of_marks_do_not_overlap() {
        assert_eq!(spread(&[50.0, 45.0, 52.0], 10.0, 0.0, 100.0), [55.0, 45.0, 65.0]);
        // And none goes past the bottom.
        assert_eq!(spread(&[99.0, 98.0], 10.0, 0.0, 100.0), [100.0, 90.0]);
        assert_eq!(spread(&[-5.0], 10.0, 0.0, 100.0), [0.0]);
        assert!(spread(&[], 10.0, 0.0, 100.0).is_empty());
        assert!(spread(&[50.0; 20], 10.0, 0.0, 100.0).iter().all(|y| (0.0..=100.0).contains(y)));
    }

    #[test]
    fn bars_share_a_scale() {
        let svg = bars("x", &[point(Some(10.0)), point(Some(0.0)), point(None), point(Some(20.0))], 20.0);
        assert_eq!(svg.matches(r#"class="bar""#).count(), 2);
        assert!(svg.contains(r#"height="13.5""#));
        assert!(svg.contains(r#"height="27.0""#));
        assert_eq!(svg.matches(r#"class="hit""#).count(), 4);
        let over = bars("x", &[point(Some(50.0))], 20.0);
        assert!(over.contains(r#"class="bar over""#) && over.contains(r#"height="27.0""#));
    }

    #[test]
    fn scales_leave_out_the_highest_twentieth() {
        let mut points: Vec<Point> = (1..=19).map(|v| point(Some(f64::from(v)))).collect();
        points.push(point(Some(100.0)));
        points.push(point(Some(0.0)));
        points.push(point(None));
        assert_eq!(scale(&points), 19.0);
        assert_eq!(scale(&[point(Some(0.2))]), 1.0);
        assert_eq!(scale(&[point(None)]), 1.0);
    }
}
