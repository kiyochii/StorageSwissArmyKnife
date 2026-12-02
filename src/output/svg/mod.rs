//! Minimal, dependency-free SVG building blocks shared by every chart.
//!
//! Charts render into an in-memory `String` and are written to disk in one
//! step by [`save`]. This keeps rendering pure (easy to unit test) and means a
//! rendering error never leaves a half-written file behind.
//!
//! All coordinates are in SVG user units, with the origin at the top-left
//! corner and `y` growing downwards.

pub mod bar_chart;
pub mod line_chart;

use std::borrow::Cow;
use std::fs;
use std::path::Path;

use anyhow::{Context, Result};

/// Colors shared by all charts so they read as one family.
pub mod palette {
    /// Text, axes and tick marks.
    pub const INK: &str = "#263238";
    /// Horizontal guide lines behind the data.
    pub const GRID: &str = "#d6dce0";
    /// Data marks: bars, lines and points.
    pub const ACCENT: &str = "#267d85";
    /// Opaque background, so charts stay legible in dark-themed viewers.
    pub const BACKGROUND: &str = "white";
}

/// An SVG document under construction.
///
/// [`Svg::new`] opens the root element and a `<g>` that sets the default font
/// and fill; [`Svg::finish`] closes both. Methods append elements in order, so
/// later elements are painted on top of earlier ones.
pub struct Svg {
    markup: String,
}

impl Svg {
    /// Start a `width` × `height` document with an accessible `<title>`.
    pub fn new(width: u32, height: u32, title: &str) -> Self {
        let title = escape(title);
        let markup = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" role="img" aria-labelledby="title">"#
        ) + &format!(
            r#"<title id="title">{title}</title><rect width="100%" height="100%" fill="{}"/><g font-family="sans-serif" fill="{}">"#,
            palette::BACKGROUND,
            palette::INK
        ) + "\n";
        Self { markup }
    }

    /// Append a `<text>` element. `content` is escaped; `attributes` is raw
    /// markup (e.g. `font-size="13" text-anchor="end"`) and must come from
    /// trusted, internal constants only.
    pub fn text(&mut self, x: f64, y: f64, attributes: &str, content: &str) {
        let content = escape(content);
        let separator = if attributes.is_empty() { "" } else { " " };
        self.line(format!(
            r#"<text x="{x:.2}" y="{y:.2}"{separator}{attributes}>{content}</text>"#
        ));
    }

    /// Append a stroked `<path>` with path data `d`.
    pub fn path(&mut self, d: &str, stroke: &str) {
        self.line(format!(r#"<path d="{d}" fill="none" stroke="{stroke}"/>"#));
    }

    /// Append a filled rectangle.
    pub fn rect(&mut self, x: f64, y: f64, width: f64, height: f64, fill: &str) {
        self.line(format!(
            r#"<rect x="{x:.2}" y="{y:.2}" width="{width:.2}" height="{height:.2}" fill="{fill}"/>"#
        ));
    }

    /// Append a filled circle.
    pub fn circle(&mut self, cx: f64, cy: f64, radius: f64, fill: &str) {
        self.line(format!(
            r#"<circle cx="{cx:.2}" cy="{cy:.2}" r="{radius}" fill="{fill}"/>"#
        ));
    }

    /// Append an open polyline through `points`.
    pub fn polyline(&mut self, points: impl IntoIterator<Item = (f64, f64)>, stroke: &str) {
        let points = points
            .into_iter()
            .map(|(x, y)| format!("{x:.2},{y:.2}"))
            .collect::<Vec<_>>()
            .join(" ");
        self.line(format!(
            r#"<polyline fill="none" stroke="{stroke}" stroke-width="2" points="{points}"/>"#
        ));
    }

    /// Close the open elements and return the complete document.
    pub fn finish(mut self) -> String {
        self.markup.push_str("</g></svg>\n");
        self.markup
    }

    // One element per line keeps the files diff-friendly.
    fn line(&mut self, element: String) {
        self.markup.push_str(&element);
        self.markup.push('\n');
    }
}

/// Write a rendered document to a *new* file; existing files are never replaced.
pub fn save(path: &Path, markup: &str) -> Result<()> {
    use std::io::Write;
    let mut file = fs::File::create_new(path)
        .with_context(|| format!("failed to create {}", path.display()))?;
    file.write_all(markup.as_bytes())
        .with_context(|| format!("failed to write {}", path.display()))
}

/// Escape the characters that are special in XML text and attribute values.
///
/// Labels can include device paths or other user-influenced text, so anything
/// that ends up between tags goes through here.
pub fn escape(text: &str) -> Cow<'_, str> {
    if !text.contains(['&', '<', '>', '"', '\'']) {
        return Cow::Borrowed(text);
    }
    let mut escaped = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            _ => escaped.push(c),
        }
    }
    Cow::Owned(escaped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_markup_in_text_and_title() {
        assert_eq!(escape("plain"), "plain");
        assert_eq!(escape(r#"a<b>&"c'"#), "a&lt;b&gt;&amp;&quot;c&apos;");

        let mut svg = Svg::new(10, 10, "<t>");
        svg.text(1., 2., "", "x & y");
        let markup = svg.finish();
        assert!(markup.contains("<title id=\"title\">&lt;t&gt;</title>"));
        assert!(markup.contains(">x &amp; y</text>"));
        assert!(markup.ends_with("</g></svg>\n"));
    }
}
