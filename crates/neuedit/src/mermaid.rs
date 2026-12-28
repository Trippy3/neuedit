//! Mermaid code blocks rendered natively: merman -> resvg-safe SVG -> GPUI image.
//!
//! merman's default "parity" SVG puts labels in `<foreignObject>` HTML, which usvg
//! cannot draw, so the resvg-safe pipeline is required.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::{
    AnyElement, App, Entity, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _,
    StyledImage as _, Window, div, img, px,
};
use merman::theme::Color;
use merman::{MermaidEngine, SourcePresentationConfig};

use crate::picture::Drawing;
use crate::picture::shelf::{self, Shelf};

#[derive(Clone, Debug, PartialEq, Eq)]
struct MermaidNode {
    source: String,
}

#[derive(Clone)]
struct Rendered {
    drawing: Drawing,
    width: f32,
    height: f32,
}

type Cache = Mutex<HashMap<(String, bool), Result<Rendered, String>>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// Draws the diagrams of a document, and keeps them with its other pictures.
#[derive(Clone)]
pub struct MermaidPlugin(pub Entity<Shelf>);

impl MarkdownPlugin for MermaidPlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "mermaid"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        if code.lang.as_deref() != Some("mermaid") {
            return None;
        }
        let source = code.value.clone();
        let markdown = cx
            .node_source(node)
            .map(str::to_string)
            .unwrap_or_else(|| format!("```mermaid\n{source}\n```"));
        Some(
            MarkdownNode::new(
                "mermaid",
                MermaidNode {
                    source: source.clone(),
                },
            )
            .text(source)
            .markdown(markdown),
        )
    }

    fn render(&self, node: &MarkdownNode, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let node = node.data::<MermaidNode>().expect("mermaid node data");
        let dark = cx.theme().mode.is_dark();
        let rendered = render_cached(&node.source, dark);
        let undrawn = Undrawn {
            source: node.source.clone().into(),
            mono: cx.theme().mono_font_family.clone(),
            border: cx.theme().border,
            danger: cx.theme().danger,
        };
        let body: AnyElement = match rendered {
            Ok(rendered) => img(shelf::drawing(&self.0, rendered.drawing))
                .w(px(rendered.width))
                .h(px(rendered.height))
                .max_w_full()
                .with_fallback(move || undrawn.element("図を描けません"))
                .into_any_element(),
            Err(error) => undrawn.element(&error),
        };
        div().w_full().flex().justify_center().py_2().child(body)
    }
}

/// A diagram that fails to render stays readable as its source.
struct Undrawn {
    source: SharedString,
    mono: SharedString,
    border: Hsla,
    danger: Hsla,
}

impl Undrawn {
    fn element(&self, error: &str) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap_1()
            .p_2()
            .border_1()
            .border_color(self.border)
            .child(
                div()
                    .text_xs()
                    .text_color(self.danger)
                    .child(format!("Mermaid: {error}")),
            )
            .child(
                div()
                    .font_family(self.mono.clone())
                    .text_sm()
                    .child(self.source.clone()),
            )
            .into_any_element()
    }
}

fn render_cached(source: &str, dark: bool) -> Result<Rendered, String> {
    let key = (source.to_string(), dark);
    if let Some(hit) = cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(&key).cloned())
    {
        return hit;
    }
    let started = Instant::now();
    let result = render_svg(source, dark).map(|svg| {
        let (width, height) = svg_size(&svg).unwrap_or((480.0, 320.0));
        Rendered {
            drawing: Drawing::new(svg),
            width,
            height,
        }
    });
    eprintln!(
        "mermaid render: {:.1} ms ({})",
        started.elapsed().as_secs_f64() * 1e3,
        if result.is_ok() { "ok" } else { "error" }
    );
    if let Ok(mut cache) = cache().lock() {
        cache.insert(key, result.clone());
    }
    result
}

/// The background of the text around the diagram.
fn page(dark: bool) -> &'static str {
    if dark { "#002b36" } else { "#fdf6e3" }
}

/// Solarized, as the text around the diagram.
fn colors(dark: bool) -> SourcePresentationConfig {
    let page = page(dark);
    let (fill, other_fill, border, line, text) = if dark {
        ("#073642", "#0b4351", "#839496", "#93a1a1", "#fdf6e3")
    } else {
        ("#eee8d5", "#e4dcc3", "#93a1a1", "#657b83", "#073642")
    };
    SourcePresentationConfig::from_value(serde_json::json!({
        "theme": "base",
        "themeVariables": {
            "darkMode": dark,
            "background": page,
            "primaryColor": fill,
            "primaryBorderColor": border,
            "primaryTextColor": text,
            "secondaryColor": other_fill,
            "secondaryBorderColor": border,
            "secondaryTextColor": text,
            "tertiaryColor": page,
            "tertiaryBorderColor": border,
            "tertiaryTextColor": text,
            "noteBkgColor": other_fill,
            "noteBorderColor": border,
            "noteTextColor": text,
            "lineColor": line,
            "textColor": text,
            // No box behind the words on an arrow: they are often wider than it.
            "edgeLabelBackground": page,
        }
    }))
}

/// Whether the source sets a theme or its colors itself, in the settings at its start.
/// Ours are left out then: mixed with another theme's they can hide the text.
fn has_own_theme(source: &str) -> bool {
    let source = source.trim_start();
    let settings = if let Some(rest) = source.strip_prefix("---") {
        rest.split("\n---").next()
    } else if let Some(rest) = source.strip_prefix("%%{") {
        rest.split("}%%").next()
    } else {
        None
    };
    settings.is_some_and(|settings| settings.contains("theme"))
}

fn render_svg(source: &str, dark: bool) -> Result<String, String> {
    let mut builder =
        merman::Renderer::builder().with_svg_pipeline(merman::svg::SvgPipeline::resvg_safe());
    let mut engine = MermaidEngine::new();
    if !has_own_theme(source) {
        engine = engine.with_site_config(colors(dark));
        // On a clear ground, what is half clear gets a gray edge when drawn.
        let ground = Color::parse(page(dark)).map_err(|error| error.to_string())?;
        builder = builder.with_background(ground);
    }
    let renderer = builder
        .build()
        .map_err(|error| error.to_string())?
        .with_presentation_engine(engine);
    let svg = renderer
        .render_svg(source)
        .map_err(|error| error.to_string())?;
    Ok(svg.svg().to_owned())
}

/// Intrinsic size from numeric `width`/`height`, else from `viewBox`.
fn svg_size(svg: &str) -> Option<(f32, f32)> {
    let head = &svg[..svg.find('>')?];
    let attr = |name: &str| -> Option<&str> {
        let pattern = format!(" {name}=\"");
        let start = head.find(&pattern)? + pattern.len();
        let end = head[start..].find('"')?;
        Some(&head[start..start + end])
    };
    let numeric = |value: &str| value.trim_end_matches("px").parse::<f32>().ok();
    if let (Some(w), Some(h)) = (
        attr("width").and_then(numeric),
        attr("height").and_then(numeric),
    ) {
        return Some((w, h));
    }
    let parts: Vec<f32> = attr("viewBox")?
        .split([' ', ','])
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse().ok())
        .collect();
    (parts.len() == 4).then(|| (parts[2], parts[3]))
}

#[cfg(test)]
mod tests {
    use super::{has_own_theme, render_svg};

    const FLOW: &str = "flowchart LR\n  A[Start] -->|go| B[End]\n";

    #[test]
    fn diagrams_take_the_colors_of_the_text_around_them() {
        assert!(render_svg(FLOW, false).unwrap().contains("#eee8d5"));
        assert!(render_svg(FLOW, true).unwrap().contains("#073642"));
    }

    #[test]
    fn a_source_with_its_own_theme_keeps_it() {
        let front = format!("---\nconfig:\n  theme: forest\n---\n{FLOW}");
        let directive = format!("%%{{init: {{\"theme\": \"forest\"}}}}%%\n{FLOW}");
        for source in [front, directive] {
            let svg = render_svg(&source, true).unwrap();
            assert!(svg.contains("#cde498"), "forest's fill");
            assert!(!svg.contains("#fdf6e3"), "none of ours");
        }
    }

    #[test]
    fn only_the_settings_say_whose_theme_it_is() {
        assert!(!has_own_theme("flowchart LR\n  A[theme] --> B"));
        assert!(!has_own_theme(
            "---\ntitle: x\n---\nflowchart LR\n  A[theme] --> B"
        ));
        assert!(has_own_theme(
            "%%{init: {'themeVariables': {}}}%%\nflowchart LR"
        ));
    }
}
