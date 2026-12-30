//! Renders the menubar widget as an image: a play glyph + the day's time, or
//! pause bars + the elapsed time while a timer runs (on Windows and Linux only
//! the button, see SQUARE). On macOS it is drawn the way the menu bar draws
//! its own items (board #626): no ground behind it, no colour, the system
//! font, and always a template image, so the menu bar inks it for light and
//! dark and its own highlight is the only shape around it. The one exception
//! is the idle question, which sits on amber so it is seen without being read.
//!
//! Every digit is laid out in a fixed-width cell (the widest digit), so a
//! ticking clock never shifts around.

use ab_glyph::{Font, FontVec, PxScale, PxScaleFont, ScaleFont};
use std::sync::OnceLock;
use tiny_skia::{Color, ColorU8, FillRule, Paint, PathBuilder, Pixmap, Transform};

/// Backing-store scale: the menubar shows the widget at 18pt, so drawing every
/// pixel twice over keeps text and edges crisp on Retina displays.
pub const SCALE: f32 = 2.0;
const HEIGHT: u32 = 18;
/// The amber ground's corners, close to the menu bar's own highlight.
const RADIUS: f32 = 4.0;
const TEXT_SIZE: f32 = 13.0;
/// Where the clock starts, and the room after it, in points. The play/pause
/// artwork lives left of 15.
const TEXT_START: f32 = 20.0;
const TEXT_END: f32 = 5.0;
/// Where the play/pause button ends and the clock begins, in points from the
/// image's left edge: midway between the artwork (ends at 15) and the text
/// (starts at 20). The click handler in lib.rs splits the pill here.
pub const BUTTON_END: f32 = 18.0;

/// Windows draws every notification-area icon in a fixed square (16 px at
/// 100 % scaling, 32 at 200 %) and stretches whatever it is handed to fit, so
/// the wide pill would arrive squashed past reading. There the icon is the
/// pill's button alone, on the same grey, and the clock lives in the tooltip,
/// which Windows does show on hover (see `paint_tray` in lib.rs). Linux panels
/// are square too, and draw the clock beside the icon as text instead. The whole
/// icon is then one control: see `on_pill_click`.
pub const SQUARE: bool = cfg!(any(target_os = "windows", target_os = "linux"));
/// The square icon's side, in points.
const SQUARE_SIZE: f32 = 16.0;

pub enum Glyph {
    Play,
    Pause,
    /// Pause bars on an amber pill: the timer runs and its idle time waits for an answer.
    Asking,
}

static FONT: OnceLock<FontVec> = OnceLock::new();

fn font() -> &'static FontVec {
    FONT.get_or_init(|| {
        // the system font, at the weight the menu bar's own clock is set in
        #[cfg(target_os = "macos")]
        for path in ["/System/Library/Fonts/SFNS.ttf", "/System/Library/Fonts/SFNSRounded.ttf"] {
            if let Ok(bytes) = std::fs::read(path) {
                if let Ok(mut f) = FontVec::try_from_vec(bytes) {
                    use ab_glyph::VariableFont;
                    f.set_variation(b"wght", 510.0);
                    return f;
                }
            }
        }

        FontVec::try_from_vec(include_bytes!("../fonts/VarelaRound-Regular.ttf").to_vec())
            .expect("bundled fallback font is valid")
    })
}

/// What the clock reads when nothing is tracked today.
const IDLE_TEXT: &str = "0:00";

/// The widget image: `Some("1:20")` renders the running state, `None` idle.
///
/// On macOS this is a template image (black + alpha only): the menubar
/// recolors it per appearance — black on a light menubar, white on a dark
/// one — which is the HIG-sanctioned way to adapt. Running and stopped are
/// told apart by the glyph, not by colour.
pub fn render(elapsed: Option<&str>, running: bool, asking: bool) -> Option<(tauri::image::Image<'static>, bool)> {
    if SQUARE {
        return to_image(render_square(elapsed, running, asking)?, false);
    }
    match (elapsed, running) {
        // idle time waits for an answer: the whole pill is amber, so it is seen without being read
        (Some(t), true) if asking => render_custom(Glyph::Asking, t, false),
        (Some(t), true) => render_custom(Glyph::Pause, t, true),
        // stopped, with time on the clock today
        (Some(t), false) => render_custom(Glyph::Play, t, true),
        // nothing tracked today at all
        (None, _) => render_custom(Glyph::Play, IDLE_TEXT, true),
    }
}

fn render_custom(glyph: Glyph, text: &str, template: bool) -> Option<(tauri::image::Image<'static>, bool)> {
    to_image(render_pixmap(glyph, text)?, template)
}

fn to_image(pixmap: Pixmap, template: bool) -> Option<(tauri::image::Image<'static>, bool)> {
    // premultiplied tiny-skia pixels -> straight RGBA for the tray
    let (width, height) = (pixmap.width(), pixmap.height());
    let rgba: Vec<u8> = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let d = p.demultiply();
            [d.red(), d.green(), d.blue(), d.alpha()]
        })
        .collect();

    Some((tauri::image::Image::new_owned(rgba, width, height), template))
}

fn render_pixmap(glyph: Glyph, text: &str) -> Option<Pixmap> {
    let scaled = font().as_scaled(PxScale::from(TEXT_SIZE));
    let raster = font().as_scaled(PxScale::from(TEXT_SIZE * SCALE));
    let text_width: f32 = text.chars().map(|ch| char_cell(&scaled, ch)).sum();

    // the clock widens the image only when it gains a digit
    let width = (TEXT_START + text_width + TEXT_END).ceil();

    let mut pixmap = Pixmap::new((width * SCALE) as u32, (HEIGHT as f32 * SCALE) as u32)?;
    let scale = Transform::from_scale(SCALE, SCALE);

    // No ground of our own: the menu bar's highlight is the shape around the
    // item. Only the idle question gets one, the same size as the image so
    // the clock does not move when it appears.
    if matches!(glyph, Glyph::Asking) {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(0xfb, 0xbf, 0x24, 0xff));
        paint.anti_alias = true;
        let ground = rounded_rect(0.0, 0.0, width, HEIGHT as f32, RADIUS)?;
        pixmap.fill_path(&ground, &paint, FillRule::Winding, scale, None);
    }

    let mut ink = Paint::default();
    ink.set_color(Color::BLACK);
    ink.anti_alias = true;
    draw_glyph(&mut pixmap, glyph, ink, scale)?;

    draw_text(&mut pixmap, &raster, text, TEXT_START * SCALE);

    Some(pixmap)
}

/// The play/pause artwork, laid out for the pill (centred on 9.5, 9 in points);
/// `at` places and scales it.
fn draw_glyph(pixmap: &mut Pixmap, glyph: Glyph, mut ink: Paint, at: Transform) -> Option<()> {
    match glyph {
        Glyph::Pause | Glyph::Asking => {
            // Windows and Linux keep the branding green on their grey tile; the
            // macOS item takes the menu bar's ink (see `render`)
            if SQUARE && matches!(glyph, Glyph::Pause) {
                ink.set_color(Color::from_rgba8(0x16, 0xa3, 0x4a, 0xff));
            }
            for x in [5.0f32, 9.0] {
                let bar = rounded_rect(x, 5.0, 3.0, 8.0, 1.0)?;
                pixmap.fill_path(&bar, &ink, FillRule::Winding, at, None);
            }
        }
        Glyph::Play => {
            let mut pb = PathBuilder::new();
            pb.move_to(5.5, 4.5);
            pb.line_to(13.5, 9.0);
            pb.line_to(5.5, 13.5);
            pb.close();
            pixmap.fill_path(&pb.finish()?, &ink, FillRule::Winding, at, None);
        }
    }
    Some(())
}

/// The Windows icon (see SQUARE): the pill's grey with its button on it —
/// green pause bars while running, a black play glyph when the day has time
/// on the clock, and a faded one when nothing is tracked today.
fn render_square(elapsed: Option<&str>, running: bool, asking: bool) -> Option<Pixmap> {
    let side = (SQUARE_SIZE * SCALE) as u32;
    let mut pixmap = Pixmap::new(side, side)?;
    let scale = Transform::from_scale(SCALE, SCALE);

    let mut paint = Paint::default();
    // amber while idle time waits for an answer, like the pill
    paint.set_color(if asking && running {
        Color::from_rgba8(0xfb, 0xbf, 0x24, 0xff)
    } else {
        Color::from_rgba8(0xd9, 0xd9, 0xd9, 0xff)
    });
    paint.anti_alias = true;
    let tile = rounded_rect(0.0, 0.0, SQUARE_SIZE, SQUARE_SIZE, 3.0)?;
    pixmap.fill_path(&tile, &paint, FillRule::Winding, scale, None);

    let mut ink = Paint::default();
    ink.anti_alias = true;
    let (glyph, nudge) = match (elapsed, running) {
        (Some(_), true) => (Glyph::Pause, -0.5),
        // a triangle's visual centre sits left of its box's: nudge it right
        _ => (Glyph::Play, -1.0),
    };
    ink.set_color(if elapsed.is_some() {
        Color::BLACK
    } else {
        Color::from_rgba8(0x00, 0x00, 0x00, 0x80)
    });
    // the pill's artwork is centred on (9.5, 9); the square's centre is (8, 8)
    draw_glyph(&mut pixmap, glyph, ink, scale.pre_translate(nudge, -1.0))?;
    Some(pixmap)
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

/// The room a character gets: the widest digit for anything that changes as
/// the clock ticks, and its own advance for the colon, which never does (a
/// colon alone in a digit's cell reads as "1 : 20").
fn char_cell(scaled: &PxScaleFont<&'static FontVec>, ch: char) -> f32 {
    if ch == ':' {
        scaled.h_advance(scaled.glyph_id(ch))
    } else {
        digit_cell(scaled)
    }
}

/// The widest digit's advance.
fn digit_cell(scaled: &PxScaleFont<&'static FontVec>) -> f32 {
    "0123456789"
        .chars()
        .map(|c| scaled.h_advance(scaled.glyph_id(c)))
        .fold(0.0, f32::max)
}

fn draw_text(pixmap: &mut Pixmap, scaled: &PxScaleFont<&'static FontVec>, text: &str, x: f32) {
    // measure the actual ink extents at a zero baseline, then centre exactly
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        let glyph = id.with_scale_and_position(scaled.scale(), ab_glyph::point(0.0, 0.0));
        if let Some(outlined) = font().outline_glyph(glyph) {
            let b = outlined.px_bounds();
            min_y = min_y.min(b.min.y);
            max_y = max_y.max(b.max.y);
        }
    }
    if min_y > max_y {
        return; // nothing to draw
    }
    let baseline = (HEIGHT as f32 * SCALE - (max_y - min_y)) / 2.0 - min_y;
    let width = pixmap.width() as i32;
    let height = pixmap.height() as i32;
    let pixels = pixmap.pixels_mut();

    let mut cell_x = x;
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        // centre each glyph inside its cell
        let cell = char_cell(scaled, ch);
        let caret = cell_x + (cell - scaled.h_advance(id)) / 2.0;
        cell_x += cell;
        let glyph = id.with_scale_and_position(scaled.scale(), ab_glyph::point(caret, baseline));
        if let Some(outlined) = font().outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px < 0 || py < 0 || px >= width || py >= height || coverage <= 0.0 {
                    return;
                }
                let idx = (py * width + px) as usize;
                let dest = pixels[idx].demultiply();
                let inv = 1.0 - coverage;
                // black ink over the destination, premultiplied on store
                pixels[idx] = ColorU8::from_rgba(
                    (dest.red() as f32 * inv) as u8,
                    (dest.green() as f32 * inv) as u8,
                    (dest.blue() as f32 * inv) as u8,
                    (255.0 * coverage + dest.alpha() as f32 * inv) as u8,
                )
                .premultiply();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_both_states() {
        let dir = std::env::temp_dir().join("zebu-tray-preview");
        std::fs::create_dir_all(&dir).unwrap();

        let idle = render_pixmap(Glyph::Play, IDLE_TEXT).unwrap();
        // drawn at SCALE x for Retina: the backing store is twice the 18pt menubar height
        assert_eq!(idle.height(), (HEIGHT as f32 * SCALE) as u32);
        idle.save_png(dir.join("idle.png")).unwrap();

        let running = render_pixmap(Glyph::Pause, "1:20").unwrap();
        // starting the day's first timer changes the glyph and nothing else
        assert_eq!(idle.width(), running.width());
        running.save_png(dir.join("running.png")).unwrap();

        let long = render_pixmap(Glyph::Pause, "12:45").unwrap();
        assert!(long.width() > running.width());
        long.save_png(dir.join("long.png")).unwrap();

        // No ground and no colour of our own (board #626): a corner is clear,
        // and every drawn pixel is black, so the menu bar can ink it itself.
        // Windows and Linux never show this image (see SQUARE), and their
        // pause bars are green.
        for image in [&idle, &running, &long] {
            assert_eq!(image.pixel(0, 0).unwrap().alpha(), 0);
            assert!(image.pixels().iter().any(|p| p.alpha() == 255));
            assert!(SQUARE || image.pixels().iter().all(|p| p.red() == 0 && p.green() == 0 && p.blue() == 0));
        }

        let asking = render_pixmap(Glyph::Asking, "1:20").unwrap();
        // the same size as the running pill, so the clock never moves; only the ground changes
        assert_eq!((asking.width(), asking.height()), (running.width(), running.height()));
        let ground = asking.pixel(asking.width() / 2, 2).unwrap().demultiply();
        assert_eq!((ground.red(), ground.green(), ground.blue()), (0xfb, 0xbf, 0x24));
        asking.save_png(dir.join("asking.png")).unwrap();
    }

    #[test]
    fn the_windows_icon_is_square_in_every_state() {
        let dir = std::env::temp_dir().join("zebu-tray-preview");
        std::fs::create_dir_all(&dir).unwrap();
        let side = (SQUARE_SIZE * SCALE) as u32;
        for (name, elapsed, running) in [("win-idle", None, false), ("win-stopped", Some("0:20"), false), ("win-running", Some("1:20"), true)] {
            let icon = render_square(elapsed, running, false).unwrap();
            assert_eq!((icon.width(), icon.height()), (side, side));
            icon.save_png(dir.join(format!("{name}.png"))).unwrap();
        }
        // the three states are told apart by the icon alone
        let idle = render_square(None, false, false).unwrap();
        let stopped = render_square(Some("0:20"), false, false).unwrap();
        let running = render_square(Some("0:20"), true, false).unwrap();
        assert_ne!(idle.data(), stopped.data());
        assert_ne!(stopped.data(), running.data());
    }
}
