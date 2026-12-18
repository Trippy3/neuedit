//! Mermaid code blocks rendered natively: merman -> resvg-safe SVG -> GPUI image.
//!
//! merman's default "parity" SVG puts labels in `<foreignObject>` HTML, which usvg
//! cannot draw, so the resvg-safe pipeline is required.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::text::{MarkdownNode, MarkdownParseContext, MarkdownPlugin, markdown_ast};
use gpui_kit::{
    AnyElement, App, Image, ImageFormat, IntoElement, ParentElement as _, Styled as _, Window, div,
    img, px,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct MermaidNode {
    source: String,
}

#[derive(Clone)]
struct Rendered {
    image: Arc<Image>,
    width: f32,
    height: f32,
}

type Cache = Mutex<HashMap<(String, bool), Result<Rendered, String>>>;

fn cache() -> &'static Cache {
    static CACHE: OnceLock<Cache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

#[derive(Clone)]
pub struct MermaidPlugin;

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
        let body: AnyElement = match rendered {
            Ok(rendered) => img(rendered.image)
                .w(px(rendered.width))
                .h(px(rendered.height))
                .max_w_full()
                .into_any_element(),
            // A diagram that fails to render stays readable as its source.
            Err(error) => div()
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .border_1()
                .border_color(cx.theme().border)
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().danger)
                        .child(format!("Mermaid: {error}")),
                )
                .child(
                    div()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_sm()
                        .child(node.source.clone()),
                )
                .into_any_element(),
        };
        div().w_full().flex().justify_center().py_2().child(body)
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
            image: Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes())),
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

fn render_svg(source: &str, dark: bool) -> Result<String, String> {
    let themed;
    let source = if dark && !source.trim_start().starts_with("%%{") {
        themed = format!("%%{{init: {{\"theme\": \"dark\"}}}}%%\n{source}");
        themed.as_str()
    } else {
        source
    };
    let renderer = merman::Renderer::builder()
        .with_svg_pipeline(merman::svg::SvgPipeline::resvg_safe())
        .build()
        .map_err(|error| error.to_string())?;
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
