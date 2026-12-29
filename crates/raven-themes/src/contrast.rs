use crate::{
    color::Color,
    css::ThemeMode,
    spec::{ResolvedPalette, ThemeSpec},
};

const MIN_TEXT: f32 = 4.5;
const MIN_MUTED: f32 = 3.0;

fn channel(value: u8) -> f32 {
    let value = f32::from(value) / 255.0;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn luminance(color: Color) -> f32 {
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

#[must_use]
pub fn ratio(first: Color, second: Color) -> f32 {
    let (high, low) = if luminance(first) >= luminance(second) {
        (luminance(first), luminance(second))
    } else {
        (luminance(second), luminance(first))
    };
    (high + 0.05) / (low + 0.05)
}

fn backdrop(mode: ThemeMode) -> Color {
    match mode {
        ThemeMode::Dark => Color::rgb(0, 0, 0),
        ThemeMode::Light => Color::WHITE,
    }
}

fn check_mode(palette: &ResolvedPalette, out: &mut Vec<String>) {
    let palette = palette.opaque(backdrop(palette.mode));
    let background = |name: &str| palette.tokens.get(name).copied();
    let targets = [
        ("main background", "background-base-lowest"),
        ("panels", "background-base-low"),
        ("cards", "background-surface-high"),
    ];
    for (label, min) in [("Text", MIN_TEXT), ("Muted text", MIN_MUTED)] {
        let token = if label == "Text" {
            "text-default"
        } else {
            "text-muted"
        };
        let Some(foreground) = palette.tokens.get(token).copied() else {
            continue;
        };
        for (where_name, target) in targets {
            let Some(found) = background(target) else {
                continue;
            };
            let measured = ratio(foreground, found);
            if measured + 0.01 < min {
                out.push(format!(
                    "{label} on {where_name} has {measured:.1}:1 contrast (needs {min:.1}:1)"
                ));
            }
        }
    }
}

#[must_use]
pub fn issues(spec: &ThemeSpec) -> Vec<String> {
    let mut out = Vec::new();
    match spec.meta.mode {
        Some(mode) => check_mode(&spec.resolve(mode), &mut out),
        None => {
            check_mode(&spec.resolve(ThemeMode::Dark), &mut out);
            check_mode(&spec.resolve(ThemeMode::Light), &mut out);
        }
    }
    out.dedup();
    out.truncate(3);
    out
}

#[cfg(test)]
mod tests {
    use super::{issues, ratio};
    use crate::{
        color::Color,
        spec::ThemeSpec,
    };

    #[test]
    fn black_on_white_is_the_highest_ratio() {
        assert!((ratio(Color::WHITE, Color::rgb(0, 0, 0)) - 21.0).abs() < 0.01);
        assert!((ratio(Color::WHITE, Color::WHITE) - 1.0).abs() < 0.01);
    }

    #[test]
    fn flags_low_contrast_text_and_accepts_clear_palettes() {
        let bad = ThemeSpec::parse_css(
            "/**\n * @name Dim\n * @description Test\n * @author Test\n * @version 1.0.0\n * @mode dark\n **/\n:root { --bg-primary: #222222; --bg-secondary: #222222; --bg-tertiary: #222222; --bg-elevated: #222222; --text-normal: #444444; --text-muted: #444444; }",
        );
        assert!(!issues(&bad).is_empty());
        let good = ThemeSpec::parse_css(
            "/**\n * @name Clear\n * @description Test\n * @author Test\n * @version 1.0.0\n * @mode dark\n **/\n:root { --bg-primary: #000000; --bg-secondary: #050505; --bg-tertiary: #000000; --bg-elevated: #101010; --text-normal: #ffffff; --text-muted: #d0d0d0; }",
        );
        assert!(issues(&good).is_empty(), "{:?}", issues(&good));
    }
}
