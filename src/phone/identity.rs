//! What tells one computer's phone app from another's on the same phone:
//! its name (phone.json's `name`, else the host name) and a color of its
//! own, picked from that name by a stable hash among the app's hues (the
//! `.n1`…`.n11` of `assets/phone/app.css`, which `app.js`'s `hue` gives a
//! tab). The name is in the manifest, the page's title, the header and
//! every push's title; the color in the header, the manifest's
//! `theme_color` and the home-screen icons, tinted here from the bundled
//! art as they are served, so no picture is drawn for each computer.

use std::io::Cursor;

use serde_json::{Value, json};

/// The app's hues, as app.css draws `.n1` to `.n11`.
pub const HUES: [&str; 11] = [
    "#8bd5ca", "#f5bde6", "#b7bdf8", "#a6da95", "#f5a97f", "#91d7e3", "#ee99a0", "#c6a0f6",
    "#e8d5a4", "#a5adcb", "#eed49f",
];

/// The art's background, which the tint takes toward the computer's hue.
const BACKGROUND: [u8; 3] = [0x11, 0x12, 0x1a];

/// How far the background goes toward the hue: enough to tell two apps
/// apart on the home screen, still dark under the art.
const TINT: f32 = 0.32;

/// How far a pixel may be from the background and still be tinted, fading
/// out to there, so the art's bars keep their colors and their edges blend.
const REACH: f32 = 90.0;

/// The computer's hue, 1 to 11 as app.css numbers them: FNV-1a over its
/// name in lower case, so one name always gets the same one.
pub fn hue_of(name: &str) -> usize {
    let hash = name
        .trim()
        .to_lowercase()
        .bytes()
        .fold(0x811c_9dc5u32, |h, b| {
            (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
        });
    hash as usize % HUES.len() + 1
}

/// The computer's color: its hue as the app draws it.
pub fn color(name: &str) -> &'static str {
    HUES[hue_of(name) - 1]
}

fn rgb(hex: &str) -> [u8; 3] {
    let n = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    [(n >> 16) as u8, (n >> 8) as u8, n as u8]
}

fn hex([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn tinted_background(name: &str) -> [u8; 3] {
    let hue = rgb(color(name));
    std::array::from_fn(|i| {
        let (from, to) = (f32::from(BACKGROUND[i]), f32::from(hue[i]));
        (from + (to - from) * TINT).round() as u8
    })
}

/// The art's background tinted toward the computer's color: the icons'
/// and the manifest's `theme_color`.
pub fn background(name: &str) -> String {
    hex(tinted_background(name))
}

/// The manifest served: the bundled one with the computer's name and color.
pub fn manifest(template: &str, name: &str) -> String {
    let mut v: Value = serde_json::from_str(template).unwrap_or_else(|_| json!({}));
    v["name"] = json!(format!("Switchboard · {name}"));
    v["short_name"] = json!(name);
    v["theme_color"] = json!(background(name));
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The page served: its title and home-screen title as the manifest's
/// name and short name, its theme color the computer's.
pub fn page(template: &str, name: &str) -> String {
    let theme = background(name);
    let name = escaped(name);
    template
        .replace(
            "<title>Switchboard</title>",
            &format!("<title>Switchboard · {name}</title>"),
        )
        .replace(
            r#"<meta name="apple-mobile-web-app-title" content="Switchboard">"#,
            &format!(r#"<meta name="apple-mobile-web-app-title" content="{name}">"#),
        )
        .replace(
            &format!(r#"<meta name="theme-color" content="{}">"#, hex(BACKGROUND)),
            &format!(r#"<meta name="theme-color" content="{theme}">"#),
        )
}

/// The SVG icon with its background in the computer's tint.
pub fn svg(template: &str, name: &str) -> String {
    template.replacen(
        &format!(r#"fill="{}""#, hex(BACKGROUND)),
        &format!(r#"fill="{}""#, background(name)),
        1,
    )
}

/// A bundled PNG icon with its background in the computer's tint; the art
/// as bundled when it can't be read.
pub fn png(bytes: &[u8], name: &str) -> Vec<u8> {
    let Ok(art) = image::load_from_memory_with_format(bytes, image::ImageFormat::Png) else {
        return bytes.to_vec();
    };
    let mut art = art.to_rgba8();
    let to = tinted_background(name);
    for pixel in art.pixels_mut() {
        let distance = (0..3)
            .map(|i| (f32::from(pixel[i]) - f32::from(BACKGROUND[i])).powi(2))
            .sum::<f32>()
            .sqrt();
        let weight = (1.0 - distance / REACH).max(0.0);
        for i in 0..3 {
            let shift = (f32::from(to[i]) - f32::from(BACKGROUND[i])) * weight;
            pixel[i] = (f32::from(pixel[i]) + shift).round().clamp(0.0, 255.0) as u8;
        }
    }
    let mut out = Cursor::new(Vec::new());
    match art.write_to(&mut out, image::ImageFormat::Png) {
        Ok(()) => out.into_inner(),
        Err(_) => bytes.to_vec(),
    }
}

/// A push's title: the computer's name, then the tab's number and name.
pub fn push_title(name: &str, index: &Value, tab_name: &str) -> String {
    format!("{name} · Tab {index} · {tab_name}")
}

/// The test notification's title, named for the computer as a tab's is.
pub fn test_title(name: &str) -> String {
    format!("{name} · Test notification from Switchboard")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hues_are_the_apps() {
        let css = include_str!("../../assets/phone/app.css");
        for (i, hue) in HUES.iter().enumerate() {
            let rule = format!(".n{} {{ color: {hue}; }}", i + 1);
            assert!(css.contains(&rule), "app.css has no {rule}");
        }
    }

    #[test]
    fn a_name_keeps_its_hue_whatever_its_case() {
        assert_eq!(hue_of("work"), hue_of("Work"));
        assert_eq!(hue_of("work"), hue_of(" work "));
        assert!((1..=HUES.len()).contains(&hue_of("")));
    }

    #[test]
    fn the_background_is_tinted_and_stays_dark() {
        let [r, g, b] = tinted_background("work");
        assert_ne!([r, g, b], BACKGROUND);
        assert!(r < 0x80 && g < 0x80 && b < 0x80);
    }

    #[test]
    fn the_page_names_the_computer_escaped() {
        let page = page(include_str!("../../assets/phone/index.html"), "a<b");
        assert!(
            page.contains("<title>Switchboard · a&lt;b</title>"),
            "{page}"
        );
        assert!(page.contains(r#"<meta name="apple-mobile-web-app-title" content="a&lt;b">"#));
        assert!(page.contains(&format!(
            r#"<meta name="theme-color" content="{}">"#,
            background("a<b")
        )));
    }
}
