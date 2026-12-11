//! Charts, as SVG, which the pages put in as they are.

use serde::{Deserialize, Serialize};
use std::fmt::Write;

/// A week, or whatever a chart is of: its value, if there is one, what is said of it on hover,
/// and where it links to, if anywhere.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Point {
    pub value: Option<f64>,
    pub tip: String,
    pub href: Option<String>,
}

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
/// given for. It breaks where there is no value. `name` is what it is, as it is read out.
pub fn line(name: &str, points: &[Point], labels: &[(usize, String)]) -> String {
    // As wide as the page, so that it is drawn at about its own size there.
    let (width, height, left, right, top, bottom) = (1150.0, 220.0, 40.0, 8.0, 8.0, 22.0);
    let step = (width - left - right) / points.len().max(1) as f64;
    let x = |i: usize| left + step * (i as f64 + 0.5);
    let y = |value: f64| top + (height - top - bottom) * (1.0 - value.clamp(0.0, 100.0) / 100.0);
    let mut svg = format!(
        r#"<svg class="line" viewBox="0 0 {width} {height}" role="img" aria-label="{}">"#,
        escape(name)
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
        let svg = line("x", &[point(Some(100.0)), point(Some(50.0)), point(None), point(Some(0.0))], &[]);
        let path = svg.split(r#"<path d=""#).nth(1).unwrap().split('"').next().unwrap();
        assert_eq!(path.matches('M').count(), 2);
        assert_eq!(path.matches('L').count(), 1);
        assert_eq!(svg.matches("<circle").count(), 3);
        assert_eq!(svg.matches("<title>a &lt; b</title>").count(), 4);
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
