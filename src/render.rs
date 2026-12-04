//! In-memory raster frames and image comparisons.

use std::sync::{Arc, LazyLock};

use resvg::{tiny_skia, usvg};

use crate::{
    Scene, Svg, Theme,
    compile::{self, RenderCtx},
    storyboard::{self, StoryboardOptions},
    timeline::Timeline,
};

/// A raster rendering failure.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// SVG parsing failed.
    #[error(transparent)]
    Svg(#[from] usvg::Error),
    /// The requested dimensions cannot be allocated.
    #[error("invalid raster dimensions")]
    Dimensions,
    /// PNG encoding failed.
    #[error("PNG encoding failed: {0}")]
    Png(String),
    /// Images have different dimensions.
    #[error("image dimensions differ")]
    SizeMismatch,
    /// Frame rate must be positive.
    #[error("frame rate must be positive")]
    FrameRate,
}

/// Rasterizer with a shared system font database and optional caller fonts.
pub struct Renderer {
    options: usvg::Options<'static>,
}

impl Default for Renderer {
    fn default() -> Self {
        static FONTS: LazyLock<Arc<usvg::fontdb::Database>> = LazyLock::new(|| {
            let mut database = usvg::fontdb::Database::new();
            database.load_system_fonts();
            Arc::new(database)
        });
        Self {
            options: usvg::Options {
                fontdb: Arc::clone(&FONTS),
                ..usvg::Options::default()
            },
        }
    }
}

impl Renderer {
    /// Creates a renderer using system fonts.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds caller-provided font bytes.
    pub fn add_font_data(&mut self, data: Vec<u8>) {
        Arc::make_mut(&mut self.options.fontdb).load_font_data(data);
    }

    /// Rasterizes an SVG at the requested width while preserving its aspect ratio.
    ///
    /// # Errors
    /// Returns an error for invalid SVG or unallocatable dimensions.
    pub fn rasterise(&self, svg: &Svg, width: u32) -> Result<tiny_skia::Pixmap, RenderError> {
        let tree = without_page_variables(svg.as_str(), &self.options)?;
        let size = tree
            .size()
            .to_int_size()
            .scale_to_width(width)
            .ok_or(RenderError::Dimensions)?;
        let mut pixels =
            tiny_skia::Pixmap::new(size.width(), size.height()).ok_or(RenderError::Dimensions)?;
        #[expect(
            clippy::cast_precision_loss,
            reason = "Raster dimensions are represented by the renderer as f32"
        )]
        let scale = width as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        Ok(pixels)
    }

    /// Encodes one sampled timeline frame as PNG.
    ///
    /// # Errors
    /// Returns rasterization or encoding errors.
    pub fn frame_png(
        &self,
        timeline: &Timeline,
        time: f64,
        width: u32,
    ) -> Result<Vec<u8>, RenderError> {
        encode(&self.rasterise(
            &compile::frame(timeline, time, &RenderCtx::default()),
            width,
        )?)
    }

    /// Samples frames at a fixed rate, excluding the terminal endpoint.
    ///
    /// # Errors
    /// Returns an error for a zero frame rate.
    pub fn frames<'renderer>(
        &'renderer self,
        scene: &'renderer dyn Scene,
        fps: u32,
        width: u32,
    ) -> Result<impl Iterator<Item = Result<Vec<u8>, RenderError>> + 'renderer, RenderError> {
        if fps == 0 {
            return Err(RenderError::FrameRate);
        }
        Ok((0..u32::MAX)
            .map(move |index| f64::from(index) / f64::from(fps))
            .take_while(move |time| *time < scene.duration().as_secs_f64())
            .map(move |time| self.frame_png(scene.timeline(), time, width)))
    }

    /// Rasterizes a storyboard sheet.
    ///
    /// # Errors
    /// Returns rasterization or encoding errors.
    pub fn storyboard_png(
        &self,
        title: &str,
        scenes: &[&dyn Scene],
        theme: &Theme,
        options: &StoryboardOptions,
        width: u32,
    ) -> Result<Vec<u8>, RenderError> {
        encode(&self.rasterise(
            &storyboard::storyboard(title, scenes, theme, options),
            width,
        )?)
    }

    /// Compares the outgoing and incoming frames without captions.
    ///
    /// # Errors
    /// Returns rendering errors or an error for different raster dimensions.
    pub fn seam_difference(
        &self,
        first: &dyn Scene,
        second: &dyn Scene,
        width: u32,
    ) -> Result<f64, RenderError> {
        let options = RenderCtx {
            captions: false,
            ..RenderCtx::default()
        };
        let first = self.rasterise(
            &compile::frame(first.timeline(), first.duration().as_secs_f64(), &options),
            width,
        )?;
        let second = self.rasterise(&compile::frame(second.timeline(), 0.0, &options), width)?;
        pixel_difference(&first, &second)
    }
}

/// The parsed SVG without `style` declarations naming a page variable, which the rasteriser has no
/// page to resolve.
///
/// usvg prefers a style declaration to the attribute and paints an unknown fill black, so the
/// literal paint is only reached once the themed declaration is gone.
fn without_page_variables(svg: &str, options: &usvg::Options) -> Result<usvg::Tree, usvg::Error> {
    let document = roxmltree::Document::parse_with_options(
        svg,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        },
    )?;
    let mut edits = Vec::new();
    for node in document.descendants() {
        for attribute in node.attributes() {
            let value = attribute.value();
            if attribute.name() != "style" || !value.contains(PAGE_VARIABLE) {
                continue;
            }
            let kept: Vec<&str> = value
                .split(';')
                .filter(|declaration| !declaration.contains(PAGE_VARIABLE))
                .collect();
            edits.push((attribute.range_value(), escape_attribute(&kept.join(";"))));
        }
    }
    if edits.is_empty() {
        return usvg::Tree::from_xmltree(&document, options);
    }
    let mut cleaned = String::with_capacity(svg.len());
    let mut copied = 0;
    for (range, value) in edits {
        cleaned.push_str(&svg[copied..range.start]);
        cleaned.push_str(&value);
        copied = range.end;
    }
    cleaned.push_str(&svg[copied..]);
    usvg::Tree::from_str(&cleaned, options)
}

const PAGE_VARIABLE: &str = "var(--svgoat-";

fn escape_attribute(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('"', "&quot;")
}

fn encode(pixels: &tiny_skia::Pixmap) -> Result<Vec<u8>, RenderError> {
    pixels
        .encode_png()
        .map_err(|error| RenderError::Png(error.to_string()))
}

/// Mean absolute difference of premultiplied RGBA channels, normalized to zero through one.
///
/// # Errors
/// Returns an error when image dimensions differ.
pub fn pixel_difference(
    first: &tiny_skia::Pixmap,
    second: &tiny_skia::Pixmap,
) -> Result<f64, RenderError> {
    if first.width() != second.width() || first.height() != second.height() {
        return Err(RenderError::SizeMismatch);
    }
    let total: f64 = first
        .data()
        .iter()
        .zip(second.data())
        .map(|(first, second)| f64::from(first.abs_diff(*second)))
        .sum();
    Ok(total / (f64::from(first.width()) * f64::from(first.height()) * 4.0 * 255.0))
}
