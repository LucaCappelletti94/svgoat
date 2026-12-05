//! A static sheet with one frame per scene, its step id and caption.

use crate::compile::{RenderCtx, frame_element};
use crate::scene::Scene;
use crate::theme::Theme;
use crate::time::fmt_num;
use crate::xml::{Element, Node, Svg};

/// Layout of a storyboard.
#[derive(Debug, Clone, PartialEq)]
pub struct StoryboardOptions {
    /// Frames per row.
    pub columns: usize,
    /// Width of one frame in output units.
    pub frame_width: f64,
    /// Which moment of each scene to show, as a fraction of its length.
    pub at: f64,
}

impl Default for StoryboardOptions {
    fn default() -> Self {
        Self {
            columns: 4,
            frame_width: 320.0,
            at: 1.0,
        }
    }
}

/// Lays scenes out in a grid, each frame framed in ink with its caption below.
#[must_use]
pub fn storyboard(
    title: &str,
    scenes: &[&dyn Scene],
    theme: &Theme,
    options: &StoryboardOptions,
) -> Svg {
    let ink = theme.ink().to_string();
    let paper = theme.paper().to_string();
    let columns = options.columns.max(1);
    let width = options.frame_width;
    let gap = width * 0.08;
    let caption_height = width * 0.12;
    let title_height = width * 0.16;
    let frame_height = scenes.first().map_or(width * 0.75, |scene| {
        let view_box = scene.view_box();
        width * view_box.height / view_box.width
    });
    let cell_height = frame_height + caption_height + gap;
    let rows = scenes.len().div_ceil(columns);
    let as_f64 = |count: usize| f64::from(u32::try_from(count).unwrap_or(u32::MAX));
    let total_width = as_f64(columns) * (width + gap) + gap;
    let total_height = title_height + as_f64(rows) * cell_height + gap;
    let mut root = Element::new("svg")
        .with(
            "viewBox",
            format!("0 0 {} {}", fmt_num(total_width), fmt_num(total_height)),
        )
        .child(
            Element::new("rect")
                .with("width", "100%")
                .with("height", "100%")
                .with("fill", paper),
        )
        .child(
            Element::new("text")
                .with("x", fmt_num(gap))
                .with("y", fmt_num(title_height * 0.65))
                .with("font-family", "sans-serif")
                .with("font-size", fmt_num(title_height * 0.45))
                .with("font-weight", "bold")
                .with("fill", ink.clone())
                .child(title),
        );
    for (index, scene) in scenes.iter().enumerate() {
        let x = gap + as_f64(index % columns) * (width + gap);
        let y = title_height + as_f64(index / columns) * cell_height;
        let time = scene.duration().as_secs_f64() * options.at.clamp(0.0, 1.0);
        let render_options = RenderCtx {
            captions: false,
            prefix: format!("f{index}-"),
            ..RenderCtx::default()
        };
        let mut frame = frame_element(scene.timeline(), time, &render_options);
        frame.set("x", fmt_num(x));
        frame.set("y", fmt_num(y));
        frame.set("width", fmt_num(width));
        frame.set("height", fmt_num(frame_height));
        root.push(frame);
        root.push(
            Element::new("rect")
                .with("x", fmt_num(x))
                .with("y", fmt_num(y))
                .with("width", fmt_num(width))
                .with("height", fmt_num(frame_height))
                .with("fill", "none")
                .with("stroke", ink.clone()),
        );
        let (step, text) = scene.caption().map_or_else(
            || (scene.id().to_owned(), String::new()),
            |caption| (caption.step.clone(), caption.text.clone()),
        );
        root.push(
            Element::new("text")
                .with("x", fmt_num(x))
                .with("y", fmt_num(y + frame_height + caption_height * 0.7))
                .with("font-family", "sans-serif")
                .with("font-size", fmt_num(caption_height * 0.45))
                .with("fill", ink.clone())
                .child(
                    Element::new("tspan")
                        .with("font-weight", "bold")
                        .child(step),
                )
                .child(Node::Text(format!(" {text}"))),
        );
    }
    Svg::from_root(root)
}
