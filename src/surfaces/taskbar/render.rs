//! Direct2D renderer shared by the taskbar host and the Settings previews.
//!
//! Draws into a 32-bit premultiplied DIB, which the host hands to
//! `UpdateLayeredWindow`. Everything is laid out in DIPs; the render target's
//! DPI maps them to device pixels. Geometry and colors follow the Windows 11
//! taskbar: 4 DIP inset, 4 DIP corners, a 6 % white hover fill with a lighter
//! top edge, Segoe UI Variable text and WinUI progress styling.
//!
//! Widgets lie along the taskbar: side by side on a horizontal taskbar,
//! stacked on a vertical one. Each widget lays out from its own origin; the
//! main axis runs along the taskbar and the cross axis spans its thickness.

#![cfg(windows)]

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::HDC,
        },
    },
    core::{HSTRING, PCWSTR, w},
};
use windows_numerics::Vector2;

use super::model::{Appearance, Icon, PacePercentage, Rgb, Row, WidgetView};
use crate::settings::TaskbarWidgetStyle;

/// Inset of the hover plate from the taskbar's long edges.
const INSET: f32 = 4.0;
const RADIUS: f32 = 4.0;
const PAD_START: f32 = 8.0;
const PAD_END: f32 = 10.0;
const ICON: f32 = 20.0;
const ICON_GAP: f32 = 8.0;
const ROW_ICON: f32 = 12.0;
const ROW_ICON_GAP: f32 = 4.0;
const LABEL_GAP: f32 = 4.0;
const RING: f32 = 28.0;
const RING_GAP: f32 = 6.0;
const UNIT_GAP: f32 = 12.0;
const NESTED: f32 = 34.0;
const DIAL: f32 = 30.0;
const DIAL_GAP: f32 = 4.0;
const COLUMN: f32 = 6.0;
const COLUMN_GAP: f32 = 4.0;
const BAR_SINGLE: f32 = 72.0;
const BAR_MULTI: f32 = 44.0;
const BAR_THICKNESS: f32 = 3.0;
const PACE_WIDTH: f32 = 1.5;
/// How far the pace mark reaches past a bar or ring stroke.
const PACE_OVERHANG: f32 = 2.5;
/// Width of the colored separator before a signed pace value, including its gap.
const PACE_PREFIX: f32 = 5.0;
/// Padding at both ends of a widget on a vertical taskbar.
const PAD_VERTICAL: f32 = 6.0;
const MAX_LABEL_CHARS: usize = 18;

/// Device geometry of the strip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Metrics {
    /// Device pixels per DIP.
    pub(crate) scale: f32,
    /// Taskbar thickness in DIPs: its height, or its width when vertical.
    pub(crate) thickness: f32,
    /// Widgets stack top to bottom on a left or right taskbar.
    pub(crate) vertical: bool,
}

impl Metrics {
    fn inner(self) -> f32 {
        (self.thickness - INSET * 2.0).max(16.0)
    }

    /// Font size of the two-line layouts; 12 DIP like the clock, smaller on
    /// the compact taskbar.
    fn line_font(self) -> f32 {
        (self.inner() / 2.0 / 1.36).clamp(8.5, 12.0)
    }

    /// Font size when `rows` lines share the taskbar height.
    fn rows_font(self, rows: usize) -> f32 {
        if rows > 2 {
            (self.inner() / rows as f32 / 1.3).clamp(8.0, 10.0)
        } else {
            (self.line_font() - 1.0).max(8.0)
        }
    }

    fn snap(self, value: f32) -> f32 {
        (value * self.scale).round() / self.scale
    }
}

/// One widget placed on the strip, with its animation state.
pub(crate) struct Item<'a> {
    pub(crate) view: &'a WidgetView,
    /// Start along the taskbar, in DIPs.
    pub(crate) offset: f32,
    /// Extent along the taskbar, in DIPs.
    pub(crate) length: f32,
    pub(crate) hover: f32,
    pub(crate) press: f32,
    pub(crate) opacity: f32,
    /// Animated fill per row; `None` rows draw only the track.
    pub(crate) progress: &'a [Option<f32>],
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Weight {
    Regular,
    Semibold,
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Primary,
    Secondary,
    Tint(Rgb),
    Pace {
        marker: Option<PacePercentage>,
        height: f32,
    },
}

enum Prim {
    Text {
        layout: IDWriteTextLayout,
        x: f32,
        y: f32,
        tone: Tone,
    },
    Icon {
        icon: Icon,
        x: f32,
        y: f32,
        size: f32,
    },
    /// A horizontal WinUI progress bar centered on `y`.
    Bar {
        x: f32,
        y: f32,
        width: f32,
        row: usize,
        color: Rgb,
        pace: Option<f32>,
    },
    /// A progress ring filling clockwise from twelve o'clock.
    Ring {
        cx: f32,
        cy: f32,
        radius: f32,
        stroke: f32,
        row: usize,
        color: Rgb,
        pace: Option<f32>,
    },
    /// A level column filling from the bottom.
    Column {
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        row: usize,
        color: Rgb,
        pace: Option<f32>,
    },
    /// A hairline divider.
    Rule { x: f32, y: f32, width: f32 },
}

struct Content {
    /// Extent along the taskbar.
    length: f32,
    prims: Vec<Prim>,
}

struct Line {
    layout: IDWriteTextLayout,
    width: f32,
    height: f32,
}

type Runs = Vec<(Line, Tone)>;

/// A bar row's label, value and reset time.
type Cells = (Option<Line>, Runs, Option<Line>);

fn runs_width(runs: &Runs) -> f32 {
    runs.iter().map(|(line, _)| line.width).sum::<f32>()
        + LABEL_GAP * runs.len().saturating_sub(1) as f32
}

fn runs_height(runs: &Runs) -> f32 {
    runs.iter().map(|(line, _)| line.height).fold(0.0, f32::max)
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct IconKey {
    name: &'static str,
    pixels: u32,
    tint: Rgb,
}

pub(crate) struct Renderer {
    factory: ID2D1Factory,
    dwrite: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    brush: ID2D1SolidColorBrush,
    round: ID2D1StrokeStyle,
    family: HSTRING,
    formats: HashMap<(u32, Weight), IDWriteTextFormat>,
    icons: HashMap<IconKey, Option<ID2D1Bitmap>>,
    dpi: f32,
}

fn color(rgb: Rgb, alpha: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(rgb[0]) / 255.0,
        g: f32::from(rgb[1]) / 255.0,
        b: f32::from(rgb[2]) / 255.0,
        a: alpha.clamp(0.0, 1.0),
    }
}

fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn truncate(label: &str) -> String {
    if label.chars().count() <= MAX_LABEL_CHARS {
        return label.to_owned();
    }
    let mut short = label
        .chars()
        .take(MAX_LABEL_CHARS - 1)
        .collect::<String>()
        .trim_end()
        .to_owned();
    short.push('\u{2026}');
    short
}

/// Point on a circle, `turn` of the way clockwise from twelve o'clock.
fn on_circle(center: Vector2, radius: f32, turn: f32) -> Vector2 {
    let angle = turn * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
    Vector2 {
        X: center.X + radius * angle.cos(),
        Y: center.Y + radius * angle.sin(),
    }
}

impl Renderer {
    pub(crate) fn new() -> windows::core::Result<Self> {
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (target, brush) = Self::create_target(&factory, 96.0)?;
            let round = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            let family = Self::resolve_family(&dwrite);
            Ok(Self {
                factory,
                dwrite,
                target,
                brush,
                round,
                family,
                formats: HashMap::new(),
                icons: HashMap::new(),
                dpi: 96.0,
            })
        }
    }

    fn create_target(
        factory: &ID2D1Factory,
        dpi: f32,
    ) -> windows::core::Result<(ID2D1DCRenderTarget, ID2D1SolidColorBrush)> {
        unsafe {
            let target = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: dpi,
                dpiY: dpi,
                usage: D2D1_RENDER_TARGET_USAGE_GDI_COMPATIBLE,
                minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
            })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = target.CreateSolidColorBrush(&color([255, 255, 255], 1.0), None)?;
            Ok((target, brush))
        }
    }

    /// Segoe UI Variable Text on Windows 11, Segoe UI before it.
    fn resolve_family(dwrite: &IDWriteFactory) -> HSTRING {
        unsafe {
            let mut collection = None;
            if dwrite
                .GetSystemFontCollection(&mut collection, false)
                .is_ok()
                && let Some(collection) = collection
            {
                let mut index = 0;
                let mut exists = windows::core::BOOL(0);
                if collection
                    .FindFamilyName(w!("Segoe UI Variable Text"), &mut index, &mut exists)
                    .is_ok()
                    && exists.as_bool()
                {
                    return HSTRING::from("Segoe UI Variable Text");
                }
            }
        }
        HSTRING::from("Segoe UI")
    }

    fn set_dpi(&mut self, scale: f32) -> windows::core::Result<()> {
        let dpi = 96.0 * scale;
        if (dpi - self.dpi).abs() > f32::EPSILON {
            unsafe { self.target.SetDpi(dpi, dpi) };
            self.dpi = dpi;
            // Icons are rasterized at device size.
            self.icons.clear();
        }
        Ok(())
    }

    fn recreate(&mut self) -> windows::core::Result<()> {
        let (target, brush) = Self::create_target(&self.factory, self.dpi)?;
        self.target = target;
        self.brush = brush;
        self.icons.clear();
        Ok(())
    }

    fn format(&mut self, size: f32, weight: Weight) -> windows::core::Result<IDWriteTextFormat> {
        let key = ((size * 100.0).round() as u32, weight);
        if let Some(format) = self.formats.get(&key) {
            return Ok(format.clone());
        }
        let format = unsafe {
            let format = self.dwrite.CreateTextFormat(
                PCWSTR(self.family.as_ptr()),
                None,
                match weight {
                    Weight::Regular => DWRITE_FONT_WEIGHT_NORMAL,
                    Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format
        };
        self.formats.insert(key, format.clone());
        Ok(format)
    }

    fn line(&mut self, text: &str, size: f32, weight: Weight) -> windows::core::Result<Line> {
        let format = self.format(size, weight)?;
        let wide = text.encode_utf16().collect::<Vec<_>>();
        unsafe {
            let layout = self
                .dwrite
                .CreateTextLayout(&wide, &format, 4096.0, 256.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(Line {
                layout,
                width: metrics.widthIncludingTrailingWhitespace,
                height: metrics.height,
            })
        }
    }

    /// A line that wraps inside `max_width`, for headings whose suffix must
    /// stay readable.
    fn wrapped(
        &mut self,
        text: &str,
        size: f32,
        weight: Weight,
        max_width: f32,
    ) -> windows::core::Result<Line> {
        let wide = text.encode_utf16().collect::<Vec<_>>();
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                PCWSTR(self.family.as_ptr()),
                None,
                match weight {
                    Weight::Regular => DWRITE_FONT_WEIGHT_NORMAL,
                    Weight::Semibold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
                },
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                w!(""),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            let layout = self
                .dwrite
                .CreateTextLayout(&wide, &format, max_width, 256.0)?;
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            Ok(Line {
                layout,
                width: metrics.widthIncludingTrailingWhitespace,
                height: metrics.height,
            })
        }
    }

    fn icon_bitmap(&mut self, icon: &Icon, size: f32) -> Option<ID2D1Bitmap> {
        let pixels = (size * self.dpi / 96.0).round().max(1.0) as u32;
        let key = IconKey {
            name: icon.name,
            pixels,
            tint: icon.tint,
        };
        if let Some(bitmap) = self.icons.get(&key) {
            return bitmap.clone();
        }
        let bitmap = rasterize_icon(icon.name, pixels, icon.tint).and_then(|data| unsafe {
            self.target
                .CreateBitmap(
                    D2D_SIZE_U {
                        width: pixels,
                        height: pixels,
                    },
                    Some(data.as_ptr().cast()),
                    pixels * 4,
                    &D2D1_BITMAP_PROPERTIES {
                        pixelFormat: D2D1_PIXEL_FORMAT {
                            format: DXGI_FORMAT_B8G8R8A8_UNORM,
                            alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                        },
                        dpiX: 96.0,
                        dpiY: 96.0,
                    },
                )
                .ok()
        });
        self.icons.insert(key, bitmap.clone());
        bitmap
    }

    /// Extent of a widget along the taskbar, in DIPs.
    pub(crate) fn measure(
        &mut self,
        view: &WidgetView,
        metrics: Metrics,
    ) -> windows::core::Result<f32> {
        self.set_dpi(metrics.scale)?;
        Ok(metrics.snap(self.content(view, metrics)?.length))
    }

    fn content(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        if metrics.vertical {
            return self.column(view, metrics);
        }
        match view.style {
            TaskbarWidgetStyle::Glance => self.glance(view, metrics),
            TaskbarWidgetStyle::Rings => self.rings(view, metrics),
            TaskbarWidgetStyle::Bars => self.bars(view, metrics),
            TaskbarWidgetStyle::Nested => self.nested(view, metrics),
            TaskbarWidgetStyle::Dials => self.dials(view, metrics),
            TaskbarWidgetStyle::Meters => self.meters(view, metrics),
        }
    }

    fn icon_size(metrics: Metrics) -> f32 {
        ICON.min(metrics.inner() - 12.0).max(12.0)
    }

    fn pace(view: &WidgetView, row: &Row) -> Option<f32> {
        row.pace_marker().filter(|_| view.show_pace)
    }

    /// Leading provider mark; returns the x where content continues.
    fn leading_icon(view: &WidgetView, metrics: Metrics, prims: &mut Vec<Prim>) -> f32 {
        if view.row_icons() {
            return PAD_START;
        }
        let Some(icon) = view.icon.clone() else {
            return PAD_START + 2.0;
        };
        let size = Self::icon_size(metrics);
        prims.push(Prim::Icon {
            icon,
            x: PAD_START,
            y: (metrics.thickness - size) / 2.0,
            size,
        });
        PAD_START + size + ICON_GAP
    }

    fn row_icon(row: &Row, x: f32, center: f32, size: f32, prims: &mut Vec<Prim>) {
        prims.push(Prim::Icon {
            icon: row.icon.clone(),
            x,
            y: center - size / 2.0,
            size,
        });
    }

    fn row_stack(
        view: &WidgetView,
        lines: Vec<Runs>,
        x: f32,
        metrics: Metrics,
        prims: &mut Vec<Prim>,
    ) -> f32 {
        if !view.row_icons() {
            return Self::stack(lines, x, metrics, false, prims);
        }
        let pitch = lines
            .iter()
            .map(runs_height)
            .fold(ROW_ICON, f32::max)
            .min(metrics.inner() / lines.len().max(1) as f32);
        let size = ROW_ICON.min(pitch);
        let block = lines.iter().map(runs_width).fold(0.0, f32::max);
        let top = (metrics.thickness - pitch * lines.len() as f32) / 2.0;
        for (index, (runs, row)) in lines.into_iter().zip(&view.rows).enumerate() {
            let center = top + pitch * (index as f32 + 0.5);
            let height = runs_height(&runs);
            Self::row_icon(row, x, center, size, prims);
            Self::place_runs(
                runs,
                x + size + ROW_ICON_GAP,
                center - height / 2.0,
                height,
                prims,
            );
        }
        size + ROW_ICON_GAP + block
    }

    /// Stacks lines vertically centered in the taskbar, left-aligned at `x`
    /// (or right-aligned to `x + block` when `right` is set).
    fn stack(
        lines: Vec<Runs>,
        x: f32,
        metrics: Metrics,
        right: bool,
        prims: &mut Vec<Prim>,
    ) -> f32 {
        let widths = lines.iter().map(runs_width).collect::<Vec<_>>();
        let block = widths.iter().copied().fold(0.0, f32::max);
        let heights = lines.iter().map(runs_height).collect::<Vec<_>>();
        let total = heights.iter().sum::<f32>();
        let mut y = (metrics.thickness - total) / 2.0;
        for ((runs, width), height) in lines.into_iter().zip(widths).zip(heights) {
            let cursor = if right { x + block - width } else { x };
            Self::place_runs(runs, cursor, y, height, prims);
            y += height;
        }
        block
    }

    /// Lays `runs` left to right from `x`, sharing the bottom edge of a
    /// line `height` tall at `y`.
    fn place_runs(runs: Runs, x: f32, y: f32, height: f32, prims: &mut Vec<Prim>) {
        let mut cursor = x;
        for (line, tone) in runs {
            let advance = line.width + LABEL_GAP;
            prims.push(Prim::Text {
                // Baselines of mixed sizes share the bottom edge.
                y: y + height - line.height,
                layout: line.layout,
                x: cursor,
                tone,
            });
            cursor += advance;
        }
    }

    fn value_tone(row: &Row) -> Tone {
        if row.progress.is_none() {
            Tone::Secondary
        } else if row.tinted {
            Tone::Tint(row.color)
        } else {
            Tone::Primary
        }
    }

    /// Keep the quota tint independent of the pace separator. All text
    /// layouts measure the same pair, including the right-aligned bars.
    fn value_runs(
        &mut self,
        view: &WidgetView,
        row: &Row,
        font: f32,
        weight: Weight,
    ) -> windows::core::Result<Runs> {
        let mut runs = Vec::with_capacity(2);
        // With the values hidden, the signed pace stands alone. A widget with
        // no pace to show anywhere keeps the value as its fallback.
        if view.show_values || !view.shows_pace_text() {
            runs.push((self.line(&row.value, font, weight)?, Self::value_tone(row)));
        }
        if let Some(percentage) = view.pace_percentage(row) {
            runs.push(self.pace_run(view, percentage, font, weight)?);
        }
        Ok(runs)
    }

    fn pace_run(
        &mut self,
        view: &WidgetView,
        percentage: PacePercentage,
        font: f32,
        weight: Weight,
    ) -> windows::core::Result<(Line, Tone)> {
        let mut line = self.line(&percentage.label(view.pace_reserve_positive), font, weight)?;
        let marker = view.color_pace.then_some(percentage);
        if marker.is_some() {
            line.width += PACE_PREFIX;
        }
        let height = line.height;
        Ok((line, Tone::Pace { marker, height }))
    }

    /// A row's pieces in reading order, as far as the widget shows them:
    /// `5h 45% 2h 13m`. Text-only designs fall back to the value rather than
    /// say nothing.
    fn row_runs(
        &mut self,
        view: &WidgetView,
        row: &Row,
        font: f32,
        value_weight: Weight,
    ) -> windows::core::Result<Runs> {
        let mut runs = Vec::with_capacity(3);
        if view.show_labels {
            runs.push((
                self.line(&truncate(&row.label), font, Weight::Regular)?,
                Tone::Secondary,
            ));
        }
        if view.has_value_text()
            || (runs.is_empty() && row.reset.is_none() && !view.style.has_graphic())
        {
            runs.extend(self.value_runs(view, row, font, value_weight)?);
        }
        if let Some(reset) = &row.reset {
            runs.push((self.line(reset, font, Weight::Regular)?, Tone::Secondary));
        }
        Ok(runs)
    }

    /// One row as a headline over a caption: the value over `label ·
    /// reset`, or whichever of them the widget shows. Empty when it shows
    /// none of them.
    fn headline(
        &mut self,
        view: &WidgetView,
        row: &Row,
        font: f32,
        weight: Weight,
        caption_font: f32,
    ) -> windows::core::Result<Vec<Runs>> {
        let label = view.show_labels.then(|| truncate(&row.label));
        let mut caption = Vec::new();
        let headline = if view.has_value_text() {
            caption.extend(label);
            caption.extend(row.reset.clone());
            self.value_runs(view, row, font, weight)?
        } else if let Some(reset) = &row.reset {
            caption.extend(label);
            vec![(self.line(reset, font, weight)?, Tone::Primary)]
        } else if let Some(label) = label {
            vec![(self.line(&label, font, weight)?, Tone::Primary)]
        } else if !view.style.has_graphic() {
            self.value_runs(view, row, font, weight)?
        } else {
            Vec::new()
        };
        let mut lines = Vec::with_capacity(2);
        if !headline.is_empty() {
            lines.push(headline);
        }
        if !caption.is_empty() {
            lines.push(vec![(
                self.line(&caption.join(" \u{00b7} "), caption_font, Weight::Regular)?,
                Tone::Secondary,
            )]);
        }
        Ok(lines)
    }

    /// One line per row, stacked beside a graphic at `x`; returns the
    /// width used, nothing when the widget writes nothing.
    fn values_beside(
        &mut self,
        view: &WidgetView,
        x: f32,
        metrics: Metrics,
        prims: &mut Vec<Prim>,
    ) -> windows::core::Result<f32> {
        if !view.has_text() && !view.row_icons() {
            return Ok(0.0);
        }
        let font = metrics.rows_font(view.rows.len());
        let mut lines = Vec::with_capacity(view.rows.len());
        for row in &view.rows {
            lines.push(self.row_runs(view, row, font, Weight::Semibold)?);
        }
        Ok(Self::row_stack(view, lines, x, metrics, prims))
    }

    fn glance(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        let mut prims = Vec::new();
        let x = Self::leading_icon(view, metrics, &mut prims);
        let font = metrics.line_font();
        let lines = if let [row] = view.rows.as_slice() {
            self.headline(view, row, font, Weight::Semibold, font)?
        } else {
            let mut lines = Vec::new();
            for row in &view.rows {
                lines.push(self.row_runs(view, row, font, Weight::Semibold)?);
            }
            lines
        };
        let block = Self::row_stack(view, lines, x, metrics, &mut prims);
        Ok(Content {
            length: x + block + PAD_END,
            prims,
        })
    }

    fn bars(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        let mut prims = Vec::new();
        let mut x = Self::leading_icon(view, metrics, &mut prims);
        let icon_x = x;
        let row_icon_size = ROW_ICON.min(metrics.inner() / view.rows.len().max(1) as f32);
        if view.row_icons() {
            x += row_icon_size + ROW_ICON_GAP;
        }
        if !view.has_text() {
            // The bars alone, evenly spaced around the middle.
            let width = if view.rows.len() > 1 {
                BAR_MULTI
            } else {
                BAR_SINGLE
            };
            let pitch = if view.row_icons() {
                (row_icon_size + 2.0).min(metrics.inner() / view.rows.len().max(1) as f32)
            } else {
                8.0
            };
            let top = (metrics.thickness - pitch * (view.rows.len() as f32 - 1.0)) / 2.0;
            for (index, row) in view.rows.iter().enumerate() {
                if view.row_icons() {
                    Self::row_icon(
                        row,
                        icon_x,
                        top + pitch * index as f32,
                        row_icon_size,
                        &mut prims,
                    );
                }
                prims.push(Prim::Bar {
                    x,
                    y: top + pitch * index as f32,
                    width,
                    row: index,
                    color: row.color,
                    pace: Self::pace(view, row),
                });
            }
            return Ok(Content {
                length: x + width + PAD_END,
                prims,
            });
        }
        if let [row] = view.rows.as_slice() {
            // `label · reset` over the bar's start, the value over its end.
            let font = metrics.line_font();
            let mut caption = Vec::new();
            if view.show_labels {
                caption.push(truncate(&row.label));
            }
            caption.extend(row.reset.clone());
            let caption = if caption.is_empty() {
                None
            } else {
                Some(self.line(&caption.join(" \u{00b7} "), font - 1.0, Weight::Regular)?)
            };
            let value = if view.has_value_text() {
                self.value_runs(view, row, font, Weight::Semibold)?
            } else {
                Vec::new()
            };
            let caption_width = caption.as_ref().map_or(0.0, |line| line.width + 12.0);
            let value_width = runs_width(&value);
            let width = BAR_SINGLE.max(caption_width + value_width);
            let text_height =
                runs_height(&value).max(caption.as_ref().map_or(0.0, |line| line.height));
            let gap = 5.0;
            let top = (metrics.thickness - text_height - gap - BAR_THICKNESS) / 2.0;
            if let Some(caption) = caption {
                prims.push(Prim::Text {
                    x,
                    y: top + text_height - caption.height,
                    layout: caption.layout,
                    tone: Tone::Secondary,
                });
            }
            Self::place_runs(value, x + width - value_width, top, text_height, &mut prims);
            prims.push(Prim::Bar {
                x,
                y: top + text_height + gap + BAR_THICKNESS / 2.0,
                width,
                row: 0,
                color: row.color,
                pace: Self::pace(view, row),
            });
            return Ok(Content {
                length: x + width + PAD_END,
                prims,
            });
        }
        // Columns: label | bar | value | reset.
        let count = view.rows.len().max(1) as f32;
        let font = metrics.rows_font(view.rows.len());
        let mut cells = Vec::with_capacity(view.rows.len());
        for row in &view.rows {
            let label = if view.show_labels {
                Some(self.line(&truncate(&row.label), font, Weight::Regular)?)
            } else {
                None
            };
            let value = if view.has_value_text() {
                self.value_runs(view, row, font, Weight::Semibold)?
            } else {
                Vec::new()
            };
            let reset = match &row.reset {
                Some(reset) => Some(self.line(reset, font, Weight::Regular)?),
                None => None,
            };
            cells.push((label, value, reset));
        }
        let widest = |pick: fn(&Cells) -> Option<&Line>| {
            cells
                .iter()
                .filter_map(pick)
                .map(|line| line.width)
                .fold(0.0, f32::max)
        };
        let label_width = widest(|cell| cell.0.as_ref());
        let value_width = cells
            .iter()
            .map(|cell| runs_width(&cell.1))
            .fold(0.0, f32::max);
        let reset_width = widest(|cell| cell.2.as_ref());
        let pitch = cells
            .iter()
            .map(|(label, value, reset)| {
                label
                    .iter()
                    .chain(reset)
                    .map(|line| line.height)
                    .fold(runs_height(value), f32::max)
            })
            .fold(0.0, f32::max)
            .min((metrics.inner() - 2.0) / count);
        let top = (metrics.thickness - pitch * count) / 2.0;
        let bar_x = if label_width > 0.0 {
            x + label_width + 6.0
        } else {
            x
        };
        let value_x = bar_x + BAR_MULTI + 6.0;
        let reset_x = if value_width > 0.0 {
            value_x + value_width + LABEL_GAP + 2.0
        } else {
            value_x
        };
        let end = if value_width + reset_width > 0.0 {
            reset_x + reset_width
        } else {
            bar_x + BAR_MULTI
        };
        for (index, ((label, value, reset), row)) in cells.into_iter().zip(&view.rows).enumerate() {
            let center = top + pitch * (index as f32 + 0.5);
            if view.row_icons() {
                Self::row_icon(row, icon_x, center, row_icon_size.min(pitch), &mut prims);
            }
            if let Some(label) = label {
                prims.push(Prim::Text {
                    x,
                    y: center - label.height / 2.0,
                    layout: label.layout,
                    tone: Tone::Secondary,
                });
            }
            prims.push(Prim::Bar {
                x: bar_x,
                y: center,
                width: BAR_MULTI,
                row: index,
                color: row.color,
                pace: Self::pace(view, row),
            });
            let left = value_x + value_width - runs_width(&value);
            let height = runs_height(&value);
            Self::place_runs(value, left, center - height / 2.0, height, &mut prims);
            if let Some(reset) = reset {
                prims.push(Prim::Text {
                    x: reset_x,
                    y: center - reset.height / 2.0,
                    layout: reset.layout,
                    tone: Tone::Secondary,
                });
            }
        }
        Ok(Content {
            length: end + PAD_END,
            prims,
        })
    }

    fn rings(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        let mut prims = Vec::new();
        let diameter = RING.min(metrics.inner() - 8.0).max(16.0);
        let stroke = if diameter >= 24.0 { 3.0 } else { 2.5 };
        let font = metrics.line_font();
        let mut x = PAD_START;
        for (index, row) in view.rows.iter().enumerate() {
            if index > 0 {
                x += if view.has_text() { UNIT_GAP } else { RING_GAP };
            }
            let cx = x + diameter / 2.0;
            let cy = metrics.thickness / 2.0;
            prims.push(Prim::Ring {
                cx,
                cy,
                radius: (diameter - stroke) / 2.0,
                stroke,
                row: index,
                color: row.color,
                pace: Self::pace(view, row),
            });
            if view.icon.is_some() {
                let size = (diameter * 0.46).round();
                prims.push(Prim::Icon {
                    icon: row.icon.clone(),
                    x: cx - size / 2.0,
                    y: cy - size / 2.0,
                    size,
                });
            }
            x += diameter;
            let lines = self.headline(view, row, font, Weight::Semibold, font - 1.0)?;
            if lines.is_empty() {
                continue;
            }
            x += RING_GAP;
            x += Self::stack(lines, x, metrics, false, &mut prims);
        }
        Ok(Content {
            length: x + PAD_END,
            prims,
        })
    }

    /// Concentric rings centered at `center`, the first indicator outermost.
    /// Returns the diameter of the free disc inside the innermost ring.
    fn concentric(view: &WidgetView, center: Vector2, diameter: f32, prims: &mut Vec<Prim>) -> f32 {
        let count = view.rows.len().max(1);
        let stroke = if count > 2 { 2.5 } else { 3.0 };
        let gap = 1.5;
        let mut radius = (diameter - stroke) / 2.0;
        for (index, row) in view.rows.iter().enumerate() {
            if index > 0 {
                radius -= stroke + gap;
            }
            prims.push(Prim::Ring {
                cx: center.X,
                cy: center.Y,
                radius,
                stroke,
                row: index,
                color: row.color,
                pace: Self::pace(view, row),
            });
        }
        ((radius - stroke / 2.0) * 2.0 - 3.0).max(0.0)
    }

    fn nested(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        let mut prims = Vec::new();
        let diameter = NESTED.min(metrics.inner() - 6.0).max(18.0);
        // Two rings leave room for the mark inside; three push it out front.
        let inside = view.rows.len() <= 2;
        let mut x = if inside {
            PAD_START
        } else {
            Self::leading_icon(view, metrics, &mut prims)
        };
        let center = Vector2 {
            X: x + diameter / 2.0,
            Y: metrics.thickness / 2.0,
        };
        let hole = Self::concentric(view, center, diameter, &mut prims);
        if inside
            && !view.row_icons()
            && let Some(icon) = view.icon.clone()
        {
            let size = hole.min(16.0).floor();
            if size >= 8.0 {
                prims.push(Prim::Icon {
                    icon,
                    x: center.X - size / 2.0,
                    y: center.Y - size / 2.0,
                    size,
                });
            }
        }
        x += diameter;
        if view.has_text() || view.row_icons() {
            x += RING_GAP + 2.0;
            x += self.values_beside(view, x, metrics, &mut prims)?;
        }
        Ok(Content {
            length: x + PAD_END,
            prims,
        })
    }

    /// The value inside a dial: the number alone, `%` would not fit.
    fn dial_text(&mut self, row: &Row, diameter: f32) -> windows::core::Result<Line> {
        let number = row.value.trim_end_matches('%');
        let size = if number.chars().count() > 2 {
            diameter * 0.3
        } else {
            diameter * 0.37
        };
        self.line(number, size.clamp(8.0, 12.0), Weight::Semibold)
    }

    fn dial(
        &mut self,
        view: &WidgetView,
        index: usize,
        center: Vector2,
        diameter: f32,
        prims: &mut Vec<Prim>,
    ) -> windows::core::Result<()> {
        let row = &view.rows[index];
        let stroke = 2.5;
        prims.push(Prim::Ring {
            cx: center.X,
            cy: center.Y,
            radius: (diameter - stroke) / 2.0,
            stroke,
            row: index,
            color: row.color,
            pace: Self::pace(view, row),
        });
        if !view.show_values {
            return Ok(());
        }
        let text = self.dial_text(row, diameter)?;
        prims.push(Prim::Text {
            x: center.X - text.width / 2.0,
            y: center.Y - text.height / 2.0,
            layout: text.layout,
            tone: Self::value_tone(row),
        });
        Ok(())
    }

    fn dials(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        let mut prims = Vec::new();
        let diameter = DIAL.min(metrics.inner() - 6.0).max(18.0);
        let mut x = Self::leading_icon(view, metrics, &mut prims);
        if view.icon.is_some() && !view.row_icons() {
            x -= ICON_GAP - DIAL_GAP;
        }
        for index in 0..view.rows.len() {
            if index > 0 {
                x += DIAL_GAP;
            }
            if view.row_icons() {
                Self::row_icon(
                    &view.rows[index],
                    x,
                    metrics.thickness / 2.0,
                    ROW_ICON,
                    &mut prims,
                );
                x += ROW_ICON + ROW_ICON_GAP;
            }
            let center = Vector2 {
                X: x + diameter / 2.0,
                Y: metrics.thickness / 2.0,
            };
            self.dial(view, index, center, diameter, &mut prims)?;
            x += diameter;
        }
        Ok(Content {
            length: x + PAD_START,
            prims,
        })
    }

    /// Level columns side by side from `x`, vertically centered on `cy`.
    fn columns(view: &WidgetView, x: f32, cy: f32, height: f32, prims: &mut Vec<Prim>) -> f32 {
        let mut cursor = x;
        for (index, row) in view.rows.iter().enumerate() {
            if index > 0 {
                cursor += COLUMN_GAP;
            }
            prims.push(Prim::Column {
                x: cursor,
                y: cy - height / 2.0,
                width: COLUMN,
                height,
                row: index,
                color: row.color,
                pace: Self::pace(view, row),
            });
            cursor += COLUMN;
        }
        cursor - x
    }

    fn meters(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        let mut prims = Vec::new();
        let mut x = Self::leading_icon(view, metrics, &mut prims);
        let height = (metrics.inner() - 10.0).max(12.0);
        x += Self::columns(view, x, metrics.thickness / 2.0, height, &mut prims);
        if view.has_text() || view.row_icons() {
            x += ICON_GAP;
            x += self.values_beside(view, x, metrics, &mut prims)?;
        }
        Ok(Content {
            length: x + PAD_END,
            prims,
        })
    }

    /// A widget on a vertical taskbar: the mark, the graphic and the values
    /// stacked top to bottom, each centered across the taskbar.
    fn column(&mut self, view: &WidgetView, metrics: Metrics) -> windows::core::Result<Content> {
        let mut prims = Vec::new();
        let cross = metrics.thickness;
        let room = (cross - INSET * 2.0 - 8.0).max(16.0);
        let middle = cross / 2.0;
        let mut y = PAD_VERTICAL;
        let style = view.style;
        // Rings carry the mark inside each ring, two nested rings inside
        // the innermost one.
        let icon_inside = style == TaskbarWidgetStyle::Rings
            || (style == TaskbarWidgetStyle::Nested && view.rows.len() <= 2);
        let icon_first = !icon_inside;
        if icon_first
            && !view.row_icons()
            && let Some(icon) = view.icon.clone()
        {
            let size = Self::icon_size(metrics).min(room);
            prims.push(Prim::Icon {
                icon,
                x: middle - size / 2.0,
                y,
                size,
            });
            y += size + 6.0;
        }
        let font = if view.rows.len() > 2 { 11.0 } else { 12.0 };
        // Value lines under the graphic; rings, dials and bars carry their
        // values with each indicator instead.
        let values = matches!(style, TaskbarWidgetStyle::Glance)
            || (matches!(
                style,
                TaskbarWidgetStyle::Nested | TaskbarWidgetStyle::Meters
            ) && (view.has_value_text() || view.row_icons()));
        match style {
            TaskbarWidgetStyle::Rings | TaskbarWidgetStyle::Dials => {
                let diameter = if style == TaskbarWidgetStyle::Dials {
                    DIAL
                } else {
                    RING
                }
                .min(room);
                for (index, row) in view.rows.iter().enumerate() {
                    let center = Vector2 {
                        X: middle,
                        Y: y + diameter / 2.0,
                    };
                    if style == TaskbarWidgetStyle::Dials {
                        if view.row_icons() {
                            Self::row_icon(
                                row,
                                middle - ROW_ICON / 2.0,
                                y + ROW_ICON / 2.0,
                                ROW_ICON,
                                &mut prims,
                            );
                            y += ROW_ICON + ROW_ICON_GAP;
                        }
                        let center = Vector2 {
                            X: middle,
                            Y: y + diameter / 2.0,
                        };
                        self.dial(view, index, center, diameter, &mut prims)?;
                        y += diameter + DIAL_GAP;
                        continue;
                    }
                    let stroke = 3.0;
                    prims.push(Prim::Ring {
                        cx: center.X,
                        cy: center.Y,
                        radius: (diameter - stroke) / 2.0,
                        stroke,
                        row: index,
                        color: row.color,
                        pace: Self::pace(view, row),
                    });
                    if view.icon.is_some() {
                        let size = (diameter * 0.46).round();
                        prims.push(Prim::Icon {
                            icon: row.icon.clone(),
                            x: center.X - size / 2.0,
                            y: center.Y - size / 2.0,
                            size,
                        });
                    }
                    y += diameter + 3.0;
                    if view.has_value_text() {
                        y += self.centered(view, row, font, middle, room, y, &mut prims)? + 3.0;
                    }
                    y += 3.0;
                }
                if style == TaskbarWidgetStyle::Dials {
                    y += 6.0 - DIAL_GAP;
                }
            }
            TaskbarWidgetStyle::Nested => {
                let diameter = NESTED.min(room);
                let center = Vector2 {
                    X: middle,
                    Y: y + diameter / 2.0,
                };
                let hole = Self::concentric(view, center, diameter, &mut prims);
                if !icon_first
                    && !view.row_icons()
                    && let Some(icon) = view.icon.clone()
                {
                    let size = hole.min(16.0).floor();
                    if size >= 8.0 {
                        prims.push(Prim::Icon {
                            icon,
                            x: center.X - size / 2.0,
                            y: center.Y - size / 2.0,
                            size,
                        });
                    }
                }
                y += diameter + 6.0;
            }
            TaskbarWidgetStyle::Meters => {
                let count = view.rows.len().max(1) as f32;
                let width = count * COLUMN + (count - 1.0) * COLUMN_GAP;
                let height = 28.0;
                Self::columns(
                    view,
                    middle - width / 2.0,
                    y + height / 2.0,
                    height,
                    &mut prims,
                );
                y += height + 6.0;
            }
            TaskbarWidgetStyle::Bars => {
                let width = room;
                for (index, row) in view.rows.iter().enumerate() {
                    if view.has_value_text() || view.row_icons() {
                        y += self.centered(view, row, font, middle, room, y, &mut prims)? + 3.0;
                    }
                    prims.push(Prim::Bar {
                        x: middle - width / 2.0,
                        y: y + BAR_THICKNESS / 2.0,
                        width,
                        row: index,
                        color: row.color,
                        pace: Self::pace(view, row),
                    });
                    y += BAR_THICKNESS + 6.0;
                }
            }
            TaskbarWidgetStyle::Glance => {}
        }
        if values {
            for row in &view.rows {
                y += self.centered(view, row, font, middle, room, y, &mut prims)?;
            }
            y += PAD_VERTICAL;
        }
        Ok(Content { length: y, prims })
    }

    /// One row's `label value` centered on `middle`, dropping the label when
    /// it does not fit `room`. Returns the line height.
    #[allow(clippy::too_many_arguments)]
    fn centered(
        &mut self,
        view: &WidgetView,
        row: &Row,
        font: f32,
        middle: f32,
        room: f32,
        y: f32,
        prims: &mut Vec<Prim>,
    ) -> windows::core::Result<f32> {
        self.centered_with(view, row, font, Weight::Semibold, middle, room, y, prims)
    }

    #[allow(clippy::too_many_arguments)]
    fn centered_with(
        &mut self,
        view: &WidgetView,
        row: &Row,
        font: f32,
        weight: Weight,
        middle: f32,
        room: f32,
        y: f32,
        prims: &mut Vec<Prim>,
    ) -> windows::core::Result<f32> {
        let mut runs = self.row_runs(view, row, font, weight)?;
        let show_icon = view.row_icons() && view.style != TaskbarWidgetStyle::Rings;
        let icon_width = if show_icon {
            ROW_ICON + ROW_ICON_GAP
        } else {
            0.0
        };
        let room = room - icon_width;
        // Preserve the original layout when even the bare value and pace
        // cannot fit together. The pace run always follows its quota, or
        // stands alone when the values are hidden (a label is dropped instead).
        if let Some(i) = runs
            .iter()
            .position(|(_, tone)| matches!(tone, Tone::Pace { .. }))
        {
            let lead = match i.checked_sub(1).map(|prev| &runs[prev]) {
                Some((line, tone)) if !matches!(tone, Tone::Secondary) => line.width + LABEL_GAP,
                _ => 0.0,
            };
            if lead + runs[i].0.width > room {
                runs.remove(i);
            }
        }
        // Too wide for the taskbar: drop the label, then the reset time.
        if runs.len() > 1 && view.show_labels && runs_width(&runs) > room {
            runs.remove(0);
        }
        if runs.len() > 1 && row.reset.is_some() && runs_width(&runs) > room {
            runs.pop();
        }
        let width = runs_width(&runs) + icon_width;
        let height = runs_height(&runs).max(if show_icon { ROW_ICON } else { 0.0 });
        let x = middle - width / 2.0;
        if show_icon {
            Self::row_icon(row, x, y + height / 2.0, ROW_ICON, prims);
        }
        Self::place_runs(runs, x + icon_width, y, height, prims);
        Ok(height)
    }

    /// Paints the strip into a DIB selected into `hdc`.
    pub(crate) fn paint(
        &mut self,
        hdc: *mut core::ffi::c_void,
        size: (i32, i32),
        metrics: Metrics,
        appearance: Appearance,
        items: &[Item<'_>],
    ) -> windows::core::Result<()> {
        self.set_dpi(metrics.scale)?;
        let result = self.paint_once(hdc, size, metrics, appearance, items);
        if let Err(error) = &result
            && error.code() == windows::Win32::Foundation::D2DERR_RECREATE_TARGET
        {
            self.recreate()?;
            return self.paint_once(hdc, size, metrics, appearance, items);
        }
        result
    }

    fn paint_once(
        &mut self,
        hdc: *mut core::ffi::c_void,
        size: (i32, i32),
        metrics: Metrics,
        appearance: Appearance,
        items: &[Item<'_>],
    ) -> windows::core::Result<()> {
        let bounds = RECT {
            left: 0,
            top: 0,
            right: size.0,
            bottom: size.1,
        };
        // Build every text layout before drawing begins.
        let mut contents = Vec::with_capacity(items.len());
        for item in items {
            contents.push(self.content(item.view, metrics)?);
        }
        unsafe {
            self.target.BindDC(HDC(hdc), &bounds)?;
            self.target.BeginDraw();
            self.target.Clear(Some(&color([0, 0, 0], 0.0)));
        }
        for (item, content) in items.iter().zip(contents) {
            self.paint_item(item, content, metrics, appearance);
        }
        unsafe { self.target.EndDraw(None, None) }
    }

    fn fill(&self, shape: &D2D1_ROUNDED_RECT, rgb: Rgb, alpha: f32) {
        unsafe {
            self.brush.SetColor(&color(rgb, alpha));
            self.target.FillRoundedRectangle(shape, &self.brush);
        }
    }

    fn paint_item(
        &mut self,
        item: &Item<'_>,
        content: Content,
        metrics: Metrics,
        appearance: Appearance,
    ) {
        let offset = metrics.snap(item.offset);
        let (plate, translate) = if metrics.vertical {
            (
                rect(
                    INSET,
                    offset,
                    metrics.thickness - INSET,
                    offset + item.length,
                ),
                windows_numerics::Matrix3x2::translation(0.0, offset),
            )
        } else {
            (
                rect(
                    offset,
                    INSET,
                    offset + item.length,
                    metrics.thickness - INSET,
                ),
                windows_numerics::Matrix3x2::translation(offset, 0.0),
            )
        };
        let plate = D2D1_ROUNDED_RECT {
            rect: plate,
            radiusX: RADIUS,
            radiusY: RADIUS,
        };
        let opacity = item.opacity.clamp(0.0, 1.0);
        // Layered windows let clicks fall through fully transparent pixels;
        // the whole plate stays hit-testable without becoming visible.
        self.fill(&plate, [255, 255, 255], 1.0 / 255.0);
        self.paint_plate(&plate, item.hover, item.press, opacity, appearance);
        // Pressed content dims like a taskbar button.
        let content_opacity = opacity * (1.0 - 0.2 * item.press);
        unsafe { self.target.SetTransform(&translate) };
        for prim in content.prims {
            self.paint_prim(prim, item.progress, metrics, appearance, content_opacity);
        }
        unsafe {
            self.target
                .SetTransform(&windows_numerics::Matrix3x2::identity());
        }
    }

    fn paint_plate(
        &self,
        plate: &D2D1_ROUNDED_RECT,
        hover: f32,
        press: f32,
        opacity: f32,
        appearance: Appearance,
    ) {
        let amount = hover.max(press) * opacity;
        if amount <= 0.001 {
            return;
        }
        let (fill, edge, edge_alpha) = if appearance.light {
            // Light taskbar buttons brighten toward white with a hairline.
            ([255, 255, 255], [0, 0, 0], 0.07)
        } else {
            ([255, 255, 255], [255, 255, 255], 0.045)
        };
        let fill_alpha = match (appearance.light, press > 0.5) {
            (false, false) => 0.0605,
            (false, true) => 0.04,
            (true, false) => 0.7,
            (true, true) => 0.5,
        };
        self.fill(plate, fill, fill_alpha * amount);
        // Elevation edge: a lighter top in dark mode, a darker bottom in light.
        unsafe {
            let top = plate.rect.top;
            let bottom = plate.rect.bottom;
            let (start, end) = if appearance.light {
                (bottom, bottom - 3.0)
            } else {
                (top, top + 3.0)
            };
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: color(edge, edge_alpha * amount),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: color(edge, 0.0),
                },
            ];
            let Ok(collection) = self.target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            ) else {
                return;
            };
            let Ok(gradient) = self.target.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: Vector2 { X: 0.0, Y: start },
                    endPoint: Vector2 { X: 0.0, Y: end },
                },
                None,
                &collection,
            ) else {
                return;
            };
            let half = 0.5 / (self.dpi / 96.0);
            let edge_rect = D2D1_ROUNDED_RECT {
                rect: rect(
                    plate.rect.left + half,
                    plate.rect.top + half,
                    plate.rect.right - half,
                    plate.rect.bottom - half,
                ),
                radiusX: RADIUS - half,
                radiusY: RADIUS - half,
            };
            self.target
                .DrawRoundedRectangle(&edge_rect, &gradient, half * 2.0, None);
        }
    }

    fn tone_color(tone: Tone, appearance: Appearance) -> (Rgb, f32) {
        match tone {
            Tone::Primary | Tone::Pace { .. } => (appearance.text(), appearance.text_alpha()),
            Tone::Secondary => (appearance.text(), appearance.secondary_alpha()),
            Tone::Tint(rgb) => (rgb, 1.0),
        }
    }

    fn track_alpha(appearance: Appearance) -> f32 {
        // WinUI ProgressBar track: ControlStrongStrokeColorDefault.
        if appearance.light { 0.446 } else { 0.545 }
    }

    /// The pace mark: white on a dark taskbar, near-black on a light one,
    /// where white would vanish.
    fn set_pace_color(&self, appearance: Appearance, opacity: f32) {
        unsafe {
            self.brush
                .SetColor(&color(appearance.text(), appearance.text_alpha() * opacity));
        }
    }

    fn paint_prim(
        &mut self,
        prim: Prim,
        progress: &[Option<f32>],
        metrics: Metrics,
        appearance: Appearance,
        opacity: f32,
    ) {
        let fill_of = |row: usize| progress.get(row).copied().flatten();
        match prim {
            Prim::Text {
                layout,
                mut x,
                y,
                tone,
            } => {
                let (rgb, alpha) = Self::tone_color(tone, appearance);
                unsafe {
                    if let Tone::Pace {
                        marker: Some(percentage),
                        height,
                    } = tone
                    {
                        self.brush
                            .SetColor(&color(percentage.color(appearance), opacity));
                        self.target.FillRectangle(
                            &rect(
                                metrics.snap(x),
                                metrics.snap(y + height * 0.2),
                                metrics.snap(x + 2.5),
                                metrics.snap(y + height * 0.8),
                            ),
                            &self.brush,
                        );
                        x += PACE_PREFIX;
                    }
                    self.brush.SetColor(&color(rgb, alpha * opacity));
                    self.target.DrawTextLayout(
                        Vector2 {
                            X: metrics.snap(x),
                            Y: metrics.snap(y),
                        },
                        &layout,
                        &self.brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                    );
                }
            }
            Prim::Icon { icon, x, y, size } => {
                if let Some(bitmap) = self.icon_bitmap(&icon, size) {
                    let (x, y) = (metrics.snap(x), metrics.snap(y));
                    let device = (size * metrics.scale).round() / metrics.scale;
                    unsafe {
                        self.target.DrawBitmap(
                            &bitmap,
                            Some(&rect(x, y, x + device, y + device)),
                            opacity,
                            D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                            None,
                        );
                    }
                }
                if let Some(badge) = &icon.badge {
                    // Keep the plate inside the icon bounds so every layout,
                    // including rings and vertical taskbars, reserves enough room.
                    let height = (size * 0.46).clamp(9.0, 14.0);
                    if let Ok(line) = self.line(&badge.text, height * 0.68, Weight::Semibold) {
                        let width = (line.width + 4.0).max(height);
                        let left = x + size - width;
                        let top = y + size - height;
                        let (background, foreground) = badge
                            .color
                            .rgb()
                            .zip(badge.color.text_rgb())
                            .map(|(background, foreground)| {
                                (Rgb::from(background), Rgb::from(foreground))
                            })
                            .unwrap_or((
                                appearance.text(),
                                if appearance.light {
                                    [255, 255, 255]
                                } else {
                                    [0, 0, 0]
                                },
                            ));
                        self.fill(
                            &D2D1_ROUNDED_RECT {
                                rect: rect(left, top, left + width, top + height),
                                radiusX: height * 0.3,
                                radiusY: height * 0.3,
                            },
                            background,
                            opacity,
                        );
                        unsafe {
                            self.brush.SetColor(&color(foreground, opacity));
                            self.target.DrawTextLayout(
                                Vector2 {
                                    X: metrics.snap(left + (width - line.width) / 2.0),
                                    Y: metrics.snap(top + (height - line.height) / 2.0),
                                },
                                &line.layout,
                                &self.brush,
                                D2D1_DRAW_TEXT_OPTIONS_NONE,
                            );
                        }
                    }
                }
            }
            Prim::Rule { x, y, width } => unsafe {
                let one = 1.0 / metrics.scale;
                self.brush.SetColor(&color(
                    appearance.text(),
                    if appearance.light { 0.08 } else { 0.0837 } * opacity,
                ));
                let y = metrics.snap(y);
                self.target
                    .FillRectangle(&rect(x, y, x + width, y + one), &self.brush);
            },
            Prim::Bar {
                x,
                y,
                width,
                row,
                color: rgb,
                pace,
            } => unsafe {
                let one = 1.0 / metrics.scale;
                let y = metrics.snap(y);
                self.brush.SetColor(&color(
                    appearance.text(),
                    Self::track_alpha(appearance) * opacity,
                ));
                self.target.FillRectangle(
                    &rect(x, y - one / 2.0, x + width, y + one / 2.0),
                    &self.brush,
                );
                if let Some(fill) = fill_of(row)
                    && fill > 0.004
                {
                    let half = BAR_THICKNESS / 2.0;
                    let length = (width * fill.clamp(0.0, 1.0)).max(BAR_THICKNESS);
                    self.fill(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(x, y - half, x + length, y + half),
                            radiusX: half,
                            radiusY: half,
                        },
                        rgb,
                        opacity,
                    );
                }
                if let Some(pace) = pace {
                    let at = metrics.snap(x + width * pace.clamp(0.0, 1.0));
                    let reach = BAR_THICKNESS / 2.0 + PACE_OVERHANG;
                    self.set_pace_color(appearance, opacity);
                    self.fill_pace(rect(
                        at - PACE_WIDTH / 2.0,
                        y - reach,
                        at + PACE_WIDTH / 2.0,
                        y + reach,
                    ));
                }
            },
            Prim::Column {
                x,
                y,
                width,
                height,
                row,
                color: rgb,
                pace,
            } => {
                let half = width / 2.0;
                let track = D2D1_ROUNDED_RECT {
                    rect: rect(x, y, x + width, y + height),
                    radiusX: half,
                    radiusY: half,
                };
                let track_alpha = if appearance.light { 0.1 } else { 0.14 };
                self.fill(&track, appearance.text(), track_alpha * opacity);
                if let Some(fill) = fill_of(row)
                    && fill > 0.004
                {
                    let level = (height * fill.clamp(0.0, 1.0)).max(width);
                    self.fill(
                        &D2D1_ROUNDED_RECT {
                            rect: rect(x, y + height - level, x + width, y + height),
                            radiusX: half,
                            radiusY: half,
                        },
                        rgb,
                        opacity,
                    );
                }
                if let Some(pace) = pace {
                    let at = metrics.snap(y + height * (1.0 - pace.clamp(0.0, 1.0)));
                    self.set_pace_color(appearance, opacity);
                    self.fill_pace(rect(
                        x - PACE_OVERHANG + 1.0,
                        at - PACE_WIDTH / 2.0,
                        x + width + PACE_OVERHANG - 1.0,
                        at + PACE_WIDTH / 2.0,
                    ));
                }
            }
            Prim::Ring {
                cx,
                cy,
                radius,
                stroke,
                row,
                color: rgb,
                pace,
            } => unsafe {
                let one = 1.0 / metrics.scale;
                let center = Vector2 { X: cx, Y: cy };
                let circle = D2D1_ELLIPSE {
                    point: center,
                    radiusX: radius,
                    radiusY: radius,
                };
                self.brush.SetColor(&color(
                    appearance.text(),
                    Self::track_alpha(appearance) * opacity,
                ));
                self.target.DrawEllipse(&circle, &self.brush, one, None);
                if let Some(fill) = fill_of(row).map(|fill| fill.clamp(0.0, 1.0))
                    && fill > 0.004
                {
                    self.brush.SetColor(&color(rgb, opacity));
                    if fill >= 0.999 {
                        self.target
                            .DrawEllipse(&circle, &self.brush, stroke, &self.round);
                    } else if let Some(arc) = self.arc(center, radius, fill) {
                        self.target
                            .DrawGeometry(&arc, &self.brush, stroke, &self.round);
                    }
                }
                if let Some(pace) = pace {
                    let reach = stroke / 2.0 + PACE_OVERHANG - 1.0;
                    let turn = pace.clamp(0.0, 1.0);
                    self.set_pace_color(appearance, opacity);
                    self.target.DrawLine(
                        on_circle(center, (radius - reach).max(0.0), turn),
                        on_circle(center, radius + reach, turn),
                        &self.brush,
                        PACE_WIDTH,
                        &self.round,
                    );
                }
            },
        }
    }

    fn fill_pace(&self, mark: D2D_RECT_F) {
        let radius = PACE_WIDTH / 2.0;
        unsafe {
            self.target.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: mark,
                    radiusX: radius,
                    radiusY: radius,
                },
                &self.brush,
            );
        }
    }

    /// Clockwise arc from twelve o'clock covering `fill` of the circle.
    fn arc(&self, center: Vector2, radius: f32, fill: f32) -> Option<ID2D1PathGeometry> {
        unsafe {
            let path = self.factory.CreatePathGeometry().ok()?;
            let sink = path.Open().ok()?;
            sink.BeginFigure(on_circle(center, radius, 0.0), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: on_circle(center, radius, fill),
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if fill > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close().ok()?;
            Some(path)
        }
    }
}

/// Transparent margin around the hover card that holds its shadow.
pub(crate) const CARD_MARGIN: f32 = 16.0;
const CARD_WIDTH: f32 = 272.0;
const CARD_PAD: f32 = 14.0;
const CARD_RADIUS: f32 = 8.0;

/// Laid-out hover card shared between measurement and painting within one frame.
pub(crate) struct CardLayout {
    scale: f32,
    height: f32,
    prims: Vec<Prim>,
    progress: Vec<Option<f32>>,
}

impl CardLayout {
    /// Size of the hover card window in DIPs, shadow margin included.
    pub(crate) fn size(&self) -> (f32, f32) {
        (
            CARD_WIDTH + CARD_MARGIN * 2.0,
            self.height + CARD_MARGIN * 2.0,
        )
    }
}

impl Renderer {
    /// The right-aligned quota and the detail lines below its bar.
    fn card_row_text(
        &mut self,
        view: &WidgetView,
        row: &Row,
        now: DateTime<Utc>,
        inner: f32,
        label_width: f32,
    ) -> windows::core::Result<(Runs, Vec<Line>)> {
        let value = self.line(&row.card_value(), 12.0, Weight::Semibold)?;
        let mut values = vec![(value, Self::value_tone(row))];
        let mut details = Vec::new();

        if let Some(detail) = row.card_detail(now) {
            if row.notes.is_empty() {
                let line = self.line(&detail, 12.0, Weight::Regular)?;
                return Ok((values, vec![line]));
            }

            // Prefer the explanation beside the reset. If it would wrap, try
            // the signed percentage beside the quota before adding a line.
            if let ([pace], Some(tip)) = (row.notes.as_slice(), row.pace) {
                let joined = self.line(&format!("{detail} · {pace}"), 12.0, Weight::Regular)?;
                if joined.width <= inner {
                    return Ok((values, vec![joined]));
                }

                let percentage = PacePercentage::from_tip(tip);
                values.push(self.pace_run(view, percentage, 12.0, Weight::Semibold)?);
                if label_width + 6.0 + runs_width(&values) <= inner {
                    let reset = self.wrapped(&detail, 12.0, Weight::Regular, inner)?;
                    return Ok((values, vec![reset]));
                }
                values.pop();
            }
            details.push(self.wrapped(&detail, 12.0, Weight::Regular, inner)?);
        }
        for note in row.notes.iter().filter(|note| !note.is_empty()) {
            details.push(self.wrapped(note, 12.0, Weight::Regular, inner)?);
        }
        Ok((values, details))
    }

    /// Hover card content, laid out from the card's top-left corner: one
    /// section per provider with every quota and today's usage. A bar's `row`
    /// indexes the card's rows flattened across sections.
    fn card_content(
        &mut self,
        view: &WidgetView,
        now: DateTime<Utc>,
    ) -> windows::core::Result<(f32, Vec<Prim>, Vec<Option<f32>>)> {
        let mut prims = Vec::new();
        let mut progress = Vec::new();
        let inner = CARD_WIDTH - CARD_PAD * 2.0;
        let mut y = CARD_PAD;
        let mut bar = 0;
        for (index, section) in view.card.iter().enumerate() {
            if index > 0 {
                y += 12.0;
                prims.push(Prim::Rule {
                    x: CARD_PAD,
                    y,
                    width: inner,
                });
                y += 12.0;
            }
            // Mark, name and plan. The heading wraps so a long instance/key
            // suffix stays readable; the masked key gets its own line.
            let name = self.wrapped(&section.title, 14.0, Weight::Semibold, inner - 24.0)?;
            let name_height = name.height;
            prims.push(Prim::Icon {
                icon: section.icon.clone(),
                x: CARD_PAD,
                y: y + 1.0,
                size: 16.0,
            });
            let name_x = CARD_PAD + 16.0 + 8.0;
            prims.push(Prim::Text {
                layout: name.layout,
                x: name_x,
                y,
                tone: Tone::Primary,
            });
            y += name_height;
            if let Some(plan) = &section.plan {
                let plan = self.line(plan, 12.0, Weight::Regular)?;
                prims.push(Prim::Text {
                    layout: plan.layout,
                    x: name_x,
                    y,
                    tone: Tone::Secondary,
                });
                y += plan.height;
            }
            if let Some(masked) = &section.key_masked {
                let masked = self.line(masked, 12.0, Weight::Regular)?;
                prims.push(Prim::Text {
                    layout: masked.layout,
                    x: name_x,
                    y,
                    tone: Tone::Secondary,
                });
                y += masked.height;
            }
            // A failed key has no rows to draw; its reason takes their place.
            if let Some(error) = &section.error {
                let error = self.wrapped(error, 12.0, Weight::Regular, inner)?;
                prims.push(Prim::Text {
                    layout: error.layout,
                    x: CARD_PAD,
                    y,
                    tone: Tone::Secondary,
                });
                y += error.height;
            }
            y += 10.0;
            for (row_index, row) in section.rows.iter().enumerate() {
                if row_index > 0 {
                    y += 12.0;
                }
                let label = self.line(&row.full_label, 12.0, Weight::Regular)?;
                let (values, details) = self.card_row_text(view, row, now, inner, label.width)?;
                let line_height = label.height.max(runs_height(&values));
                prims.push(Prim::Text {
                    layout: label.layout,
                    x: CARD_PAD,
                    y,
                    tone: Tone::Primary,
                });
                // Keep the quota top-aligned with the label even if their fonts differ.
                let mut x = CARD_PAD + inner - runs_width(&values);
                for (value, tone) in values {
                    prims.push(Prim::Text {
                        x,
                        y,
                        layout: value.layout,
                        tone,
                    });
                    x += value.width + LABEL_GAP;
                }
                y += line_height + 6.0;
                let count = row.segments.len().max(1);
                let gap = 4.0_f32.min(inner / (2. * count as f32));
                let width = (inner + gap) / count as f32 - gap;
                for i in 0..count {
                    prims.push(Prim::Bar {
                        x: CARD_PAD + (width + gap) * i as f32,
                        y: y + BAR_THICKNESS / 2.0,
                        width,
                        row: bar,
                        color: row.segments.get(i).map_or(row.color, |s| s.1),
                        pace: row.pace_marker(),
                    });
                    progress.push(row.segments.get(i).map_or(row.progress, |s| Some(s.0)));
                    bar += 1;
                }
                y += BAR_THICKNESS + 6.0;
                for detail in details {
                    let height = detail.height;
                    prims.push(Prim::Text {
                        layout: detail.layout,
                        x: CARD_PAD,
                        y,
                        tone: Tone::Secondary,
                    });
                    y += height;
                }
            }
            let today = section
                .today
                .as_deref()
                .map(|value| (crate::i18n::tr("today"), value));
            for (name, text) in section
                .details
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .chain(today)
            {
                y += 12.0;
                let label = self.wrapped(name, 12.0, Weight::Regular, inner)?;
                let value = self.wrapped(text, 12.0, Weight::Semibold, inner)?;
                let stacked = label.width + value.width + 8.0 > inner;
                let offset = if stacked { label.height } else { 0.0 };
                let height = label.height.max(offset + value.height);
                prims.push(Prim::Text {
                    layout: label.layout,
                    x: CARD_PAD,
                    y,
                    tone: Tone::Primary,
                });
                prims.push(Prim::Text {
                    x: if stacked {
                        CARD_PAD
                    } else {
                        CARD_PAD + inner - value.width
                    },
                    y: y + offset,
                    layout: value.layout,
                    tone: Tone::Primary,
                });
                y += height;
            }
        }
        y += CARD_PAD;
        Ok((y, prims, progress))
    }

    /// Lays out the hover card once so measurement and painting share the same
    /// geometry and text layouts within one frame.
    pub(crate) fn layout_card(
        &mut self,
        view: &WidgetView,
        scale: f32,
        now: DateTime<Utc>,
    ) -> windows::core::Result<CardLayout> {
        self.set_dpi(scale)?;
        let (height, prims, progress) = self.card_content(view, now)?;
        Ok(CardLayout {
            scale,
            height,
            prims,
            progress,
        })
    }

    /// Paints a laid-out hover card: a Fluent flyout surface with a soft shadow.
    /// `rise` lifts the card for its entrance, in DIPs.
    pub(crate) fn paint_card(
        &mut self,
        hdc: *mut core::ffi::c_void,
        size: (i32, i32),
        appearance: Appearance,
        layout: CardLayout,
        opacity: f32,
        rise: f32,
    ) -> windows::core::Result<()> {
        let CardLayout {
            scale,
            height,
            prims,
            progress,
        } = layout;
        self.set_dpi(scale)?;
        let bounds = RECT {
            left: 0,
            top: 0,
            right: size.0,
            bottom: size.1,
        };
        let metrics = Metrics {
            scale,
            thickness: height + CARD_MARGIN * 2.0,
            vertical: false,
        };
        let opacity = opacity.clamp(0.0, 1.0);
        unsafe {
            self.target.BindDC(HDC(hdc), &bounds)?;
            self.target.BeginDraw();
            self.target.Clear(Some(&color([0, 0, 0], 0.0)));
            let top = metrics.snap(CARD_MARGIN + rise);
            let left = CARD_MARGIN;
            // Shadow: Fluent flyout depth, 0 8 16 at 14 % (26 % dark).
            let depth = if appearance.light { 0.14 } else { 0.26 };
            let steps = 8;
            for step in 0..steps {
                let spread = step as f32 * 1.5;
                let alpha = depth * opacity * (1.0 - step as f32 / steps as f32).powi(2) / 3.0;
                self.fill(
                    &D2D1_ROUNDED_RECT {
                        rect: rect(
                            left - spread,
                            top + 6.0 - spread,
                            left + CARD_WIDTH + spread,
                            top + height + 6.0 + spread,
                        ),
                        radiusX: CARD_RADIUS + spread,
                        radiusY: CARD_RADIUS + spread,
                    },
                    [0, 0, 0],
                    alpha,
                );
            }
            let surface = D2D1_ROUNDED_RECT {
                rect: rect(left, top, left + CARD_WIDTH, top + height),
                radiusX: CARD_RADIUS,
                radiusY: CARD_RADIUS,
            };
            let (background, stroke, stroke_alpha) = if appearance.light {
                ([249, 249, 249], [0, 0, 0], 0.0578)
            } else {
                ([44, 44, 44], [0, 0, 0], 0.32)
            };
            self.fill(&surface, background, opacity);
            let half = 0.5 / scale;
            let edge = D2D1_ROUNDED_RECT {
                rect: rect(
                    left + half,
                    top + half,
                    left + CARD_WIDTH - half,
                    top + height - half,
                ),
                radiusX: CARD_RADIUS - half,
                radiusY: CARD_RADIUS - half,
            };
            self.brush.SetColor(&color(stroke, stroke_alpha * opacity));
            self.target
                .DrawRoundedRectangle(&edge, &self.brush, half * 2.0, None);
            if !appearance.light {
                // Dark flyouts carry a faint light rim inside the dark one.
                let inner = D2D1_ROUNDED_RECT {
                    rect: rect(
                        edge.rect.left + half * 2.0,
                        edge.rect.top + half * 2.0,
                        edge.rect.right - half * 2.0,
                        edge.rect.bottom - half * 2.0,
                    ),
                    radiusX: CARD_RADIUS - half * 3.0,
                    radiusY: CARD_RADIUS - half * 3.0,
                };
                self.brush.SetColor(&color([255, 255, 255], 0.06 * opacity));
                self.target
                    .DrawRoundedRectangle(&inner, &self.brush, half * 2.0, None);
            }
            self.target
                .SetTransform(&windows_numerics::Matrix3x2::translation(left, top));
        }
        for prim in prims {
            self.paint_prim(prim, &progress, metrics, appearance, opacity);
        }
        unsafe {
            self.target
                .SetTransform(&windows_numerics::Matrix3x2::identity());
            self.target.EndDraw(None, None)
        }
    }
}

/// Premultiplied BGRA alpha mask of a monochrome icon, tinted.
fn rasterize_icon(name: &str, pixels: u32, tint: Rgb) -> Option<Vec<u8>> {
    Some(
        crate::ui::icons::rasterize_alpha(name, pixels)?
            .into_iter()
            .flat_map(|alpha| {
                let channel = |value: u8| ((u16::from(value) * u16::from(alpha) + 127) / 255) as u8;
                [channel(tint[2]), channel(tint[1]), channel(tint[0]), alpha]
            })
            .collect(),
    )
}

/// Straight-alpha RGBA rendering of widgets, for previews in Settings.
pub(crate) struct Snapshot {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgba: Vec<u8>,
}

/// Renders `views` side by side the way the taskbar host lays them out.
pub(crate) fn snapshot(
    renderer: &mut Renderer,
    views: &[WidgetView],
    metrics: Metrics,
    appearance: Appearance,
    hovered: Option<usize>,
) -> Option<Snapshot> {
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
        DeleteDC, DeleteObject, SelectObject,
    };
    let mut widths = Vec::with_capacity(views.len());
    for view in views {
        widths.push(renderer.measure(view, metrics).ok()?);
    }
    let gap = super::WIDGET_GAP;
    let total = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let width = (total * metrics.scale).ceil().max(1.0) as i32;
    let height = (metrics.thickness * metrics.scale).round().max(1.0) as i32;
    let progress = views
        .iter()
        .map(|view| view.rows.iter().map(|row| row.progress).collect::<Vec<_>>())
        .collect::<Vec<_>>();
    let mut x = 0.0;
    let items = views
        .iter()
        .zip(&widths)
        .zip(&progress)
        .enumerate()
        .map(|(index, ((view, width), progress))| {
            let item = Item {
                view,
                offset: x,
                length: *width,
                hover: if hovered == Some(index) { 1.0 } else { 0.0 },
                press: 0.0,
                opacity: 1.0,
                progress,
            };
            x += width + gap;
            item
        })
        .collect::<Vec<_>>();
    unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = std::ptr::null_mut();
        let dib = CreateDIBSection(
            dc,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if dib.is_null() || bits.is_null() {
            DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, dib);
        let painted = renderer
            .paint(dc, (width, height), metrics, appearance, &items)
            .is_ok();
        let pixels = std::slice::from_raw_parts(bits as *const u8, (width * height * 4) as usize);
        let rgba = painted.then(|| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|pixel| {
                    let alpha = pixel[3];
                    let straight = |value: u8| {
                        if alpha == 0 {
                            0
                        } else {
                            ((u16::from(value) * 255 + u16::from(alpha) / 2) / u16::from(alpha))
                                .min(255) as u8
                        }
                    };
                    [
                        straight(pixel[2]),
                        straight(pixel[1]),
                        straight(pixel[0]),
                        alpha,
                    ]
                })
                .collect::<Vec<_>>()
        });
        SelectObject(dc, previous);
        DeleteObject(dib);
        DeleteDC(dc);
        rgba.map(|rgba| Snapshot {
            width: width as u32,
            height: height as u32,
            rgba,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        providers::{instances::ProviderId, registry::ProviderKind},
        quota::limits::ProviderLimits,
        settings::TaskbarWidget,
        surfaces::taskbar::model::resolve,
    };

    #[test]
    fn narrow_vertical_row_keeps_its_label_if_pace_cannot_fit() {
        let mut renderer = Renderer::new().unwrap();
        let widget = TaskbarWidget::for_provider(ProviderId::primary(ProviderKind::Codex));
        let appearance = Appearance {
            light: false,
            colored_icons: true,
            accent: [0, 120, 212],
        };
        let mut view = resolve(&widget, &ProviderLimits::default(), appearance);
        view.show_labels = true;
        let mut row = view.rows[0].clone();
        row.label = "5h".into();
        row.reset = None;
        row.value = "72%".into();
        row.progress = Some(0.72);
        row.tinted = false;
        row.pace = Some(crate::quota::limits::PaceTip {
            percent: 95.0,
            delta_percent: 23.0,
        });
        // Give the row just enough room for its original label and value.
        let plain = renderer
            .row_runs(&view, &row, 12.0, Weight::Semibold)
            .unwrap();
        let room = runs_width(&plain) + 0.5;
        view.show_pace_percentage = true;
        let mut prims = Vec::new();
        renderer
            .centered(&view, &row, 12.0, room / 2.0, room, 0.0, &mut prims)
            .unwrap();
        assert_eq!(prims.len(), 2);
        assert!(matches!(
            prims[0],
            Prim::Text {
                tone: Tone::Secondary,
                ..
            }
        ));
    }

    #[test]
    fn mixed_widget_marks_follow_rows_in_every_layout() {
        let mut renderer = Renderer::new().unwrap();
        let codex = ProviderId::primary(ProviderKind::Codex);
        let claude = ProviderId::primary(ProviderKind::Claude);
        let mut widget = TaskbarWidget::for_provider(codex);
        widget.indicators.truncate(1);
        widget
            .indicators
            .push(TaskbarWidget::for_provider(claude).indicators.remove(0));
        let appearance = Appearance {
            light: false,
            colored_icons: true,
            accent: [0, 120, 212],
        };
        for style in [
            TaskbarWidgetStyle::Glance,
            TaskbarWidgetStyle::Bars,
            TaskbarWidgetStyle::Rings,
            TaskbarWidgetStyle::Nested,
            TaskbarWidgetStyle::Dials,
            TaskbarWidgetStyle::Meters,
        ] {
            widget.style = style;
            for vertical in [false, true] {
                for text in [false, true] {
                    let mut view = resolve(&widget, &ProviderLimits::default(), appearance);
                    view.show_labels = text;
                    view.show_values = text;
                    for scale in [1.0, 1.5, 2.0] {
                        let metrics = Metrics {
                            scale,
                            thickness: 48.0,
                            vertical,
                        };
                        let content = renderer.content(&view, metrics).unwrap();
                        let icons = content
                            .prims
                            .iter()
                            .filter_map(|prim| match prim {
                                Prim::Icon { icon, size, .. } => Some((icon, size)),
                                _ => None,
                            })
                            .collect::<Vec<_>>();
                        assert_eq!(
                            icons.len(),
                            view.rows.len(),
                            "{style:?}, vertical={vertical}, text={text}"
                        );
                        for ((icon, size), row) in icons.iter().zip(&view.rows) {
                            assert_eq!(*icon, &row.icon);
                            assert!(**size <= 14.0);
                        }
                        view.icon = None;
                        assert!(
                            !renderer
                                .content(&view, metrics)
                                .unwrap()
                                .prims
                                .iter()
                                .any(|prim| matches!(prim, Prim::Icon { .. }))
                        );
                        view.icon = Some(view.rows[0].icon.clone());
                    }
                }
            }
        }
    }

    #[test]
    fn card_layout_reused_for_measure_and_paint_matches_separate_passes() {
        use windows_sys::Win32::Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection,
            DIB_RGB_COLORS, DeleteDC, DeleteObject, SelectObject,
        };

        struct TestDib {
            dc: windows_sys::Win32::Graphics::Gdi::HDC,
            bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP,
            previous: windows_sys::Win32::Graphics::Gdi::HGDIOBJ,
            bits: *const u8,
            len: usize,
        }

        impl TestDib {
            fn new(width: i32, height: i32) -> Self {
                unsafe {
                    let dc = CreateCompatibleDC(std::ptr::null_mut());
                    assert!(!dc.is_null());
                    let mut info: BITMAPINFO = std::mem::zeroed();
                    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
                    info.bmiHeader.biWidth = width;
                    info.bmiHeader.biHeight = -height;
                    info.bmiHeader.biPlanes = 1;
                    info.bmiHeader.biBitCount = 32;
                    info.bmiHeader.biCompression = BI_RGB;
                    let mut bits = std::ptr::null_mut();
                    let bitmap = CreateDIBSection(
                        dc,
                        &info,
                        DIB_RGB_COLORS,
                        &mut bits,
                        std::ptr::null_mut(),
                        0,
                    );
                    assert!(!bitmap.is_null() && !bits.is_null());
                    let previous = SelectObject(dc, bitmap);
                    Self {
                        dc,
                        bitmap,
                        previous,
                        bits: bits as *const u8,
                        len: (width * height * 4) as usize,
                    }
                }
            }

            fn bytes(&self) -> &[u8] {
                unsafe { std::slice::from_raw_parts(self.bits, self.len) }
            }
        }

        impl Drop for TestDib {
            fn drop(&mut self) {
                unsafe {
                    SelectObject(self.dc, self.previous);
                    DeleteObject(self.bitmap);
                    DeleteDC(self.dc);
                }
            }
        }

        let now = DateTime::from_timestamp(1_767_000_000, 0).unwrap();
        let codex = ProviderId::primary(ProviderKind::Codex);
        let claude = ProviderId::primary(ProviderKind::Claude);
        let limits = ProviderLimits::from_entries([
            (
                codex,
                crate::quota::limits::RateLimits {
                    primary: crate::quota::limits::LimitWindow {
                        used_percent: Some(42),
                        resets_at: Some(now + chrono::Duration::minutes(135)),
                        duration_minutes: Some(300),
                    },
                    secondary: crate::quota::limits::LimitWindow {
                        used_percent: Some(68),
                        resets_at: Some(now + chrono::Duration::days(3)),
                        duration_minutes: Some(10_080),
                    },
                    plan_type: Some("pro".into()),
                    ..crate::quota::limits::RateLimits::default()
                },
            ),
            (
                claude,
                crate::quota::limits::RateLimits {
                    primary: crate::quota::limits::LimitWindow {
                        used_percent: Some(77),
                        resets_at: Some(now + chrono::Duration::minutes(50)),
                        duration_minutes: Some(300),
                    },
                    secondary: crate::quota::limits::LimitWindow {
                        used_percent: Some(31),
                        resets_at: Some(now + chrono::Duration::days(4)),
                        duration_minutes: Some(10_080),
                    },
                    plan_type: Some("max".into()),
                    ..crate::quota::limits::RateLimits::default()
                },
            ),
        ]);

        let small_widget = TaskbarWidget::for_provider(codex);
        let mut large_widget = TaskbarWidget::for_provider(codex);
        large_widget.indicators.truncate(1);
        large_widget
            .indicators
            .push(TaskbarWidget::for_provider(claude).indicators.remove(0));

        let mut renderer = Renderer::new().unwrap();
        for light in [false, true] {
            let appearance = Appearance {
                light,
                colored_icons: true,
                accent: [0, 120, 212],
            };
            let small = resolve(&small_widget, &limits, appearance);
            let mut large = resolve(&large_widget, &limits, appearance);
            // Exercise segmented bars, wrapped details, pace notes, and error text.
            if let Some(section) = large.card.first_mut() {
                section.key_masked = Some("sk-...9a0b".into());
                section.details.push((
                    "Long wrapped detail label".into(),
                    "123.4M tokens / $42.50 today".into(),
                ));
                if let Some(row) = section.rows.first_mut() {
                    row.segments = vec![(0.35, [0, 120, 212]), (0.82, [216, 59, 1])];
                    row.pace = Some(crate::quota::limits::PaceTip {
                        percent: 55.0,
                        delta_percent: 13.0,
                    });
                    row.notes = vec!["13% in deficit".into()];
                }
            }
            if let Some(section) = large.card.last_mut() {
                section.error = Some("Sample error line for wrapped layout coverage".into());
            }

            for (name, view) in [("small", &small), ("large", &large)] {
                assert!(!view.card.is_empty());
                for scale in [1.0_f32, 1.25, 1.5, 2.0] {
                    for (opacity, rise) in [(0.72_f32, 2.24_f32), (1.0, 0.0)] {
                        // Separate measure pass followed by a fresh paint pass.
                        renderer.set_dpi(scale).unwrap();
                        let (separate_height, _, _) = renderer.card_content(view, now).unwrap();
                        let separate_size = (
                            CARD_WIDTH + CARD_MARGIN * 2.0,
                            separate_height + CARD_MARGIN * 2.0,
                        );
                        let (height, prims, _) = renderer.card_content(view, now).unwrap();
                        let separate_progress = view
                            .card
                            .iter()
                            .flat_map(|section| &section.rows)
                            .flat_map(|row| {
                                std::iter::once(row.progress)
                                    .take(usize::from(row.segments.is_empty()))
                                    .chain(row.segments.iter().map(|s| Some(s.0)))
                            })
                            .collect::<Vec<_>>();
                        let separate_layout = CardLayout {
                            scale,
                            height,
                            prims,
                            progress: separate_progress,
                        };

                        // Single-pass layout shared between measure and paint.
                        let shared_layout = renderer.layout_card(view, scale, now).unwrap();
                        assert_eq!(
                            shared_layout.size(),
                            separate_size,
                            "{name} light={light} scale={scale}"
                        );
                        let px_w = (separate_size.0 * scale).ceil() as i32;
                        let px_h = (separate_size.1 * scale).ceil() as i32;
                        let separate_dib = TestDib::new(px_w, px_h);
                        let shared_dib = TestDib::new(px_w, px_h);

                        renderer
                            .paint_card(
                                separate_dib.dc,
                                (px_w, px_h),
                                appearance,
                                separate_layout,
                                opacity,
                                rise,
                            )
                            .unwrap();
                        renderer
                            .paint_card(
                                shared_dib.dc,
                                (px_w, px_h),
                                appearance,
                                shared_layout,
                                opacity,
                                rise,
                            )
                            .unwrap();

                        assert!(
                            shared_dib.bytes().iter().any(|&b| b != 0),
                            "rendered DIB should not be blank"
                        );
                        assert_eq!(
                            shared_dib.bytes(),
                            separate_dib.bytes(),
                            "pixel mismatch for {name} light={light} scale={scale} opacity={opacity} rise={rise}"
                        );
                    }
                }
            }
        }
    }
}
