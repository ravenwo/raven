//! The Liquid Glass theme shipped in `themes/liquid-glass.theme.css`.

use raven_themes::{ThemeMode, ThemeSpec};

const CSS: &str = include_str!("../../../themes/liquid-glass.theme.css");

fn spec() -> ThemeSpec {
    ThemeSpec::parse_css(CSS)
}

#[test]
fn header_describes_the_theme() {
    let spec = spec();
    assert_eq!(spec.meta.name, "Liquid Glass");
    assert_eq!(spec.meta.author.as_deref(), Some("Raven"));
    assert_eq!(spec.meta.version.as_deref(), Some("1.0.0"));
    assert!(spec.meta.description.is_some());
    // No @mode: the theme follows Discord's dark and light appearance.
    assert_eq!(spec.meta.mode, None);
    assert!(!spec.has_shader);
}

#[test]
fn resolves_glass_palettes_in_both_modes() {
    let spec = spec();
    let dark = spec.resolve(ThemeMode::Dark);
    let light = spec.resolve(ThemeMode::Light);
    assert_eq!(dark.radius_scale, Some(1.5));
    assert_eq!(light.radius_scale, Some(1.5));

    let dark_bg = dark
        .tokens
        .get("background-primary")
        .expect("dark primary background");
    let light_bg = light
        .tokens
        .get("background-primary")
        .expect("light primary background");
    assert_ne!(dark_bg, light_bg);
    assert!(dark_bg.r < 40 && dark_bg.a == 255, "dark backdrop: {dark_bg:?}");
    assert!(light_bg.r > 200 && light_bg.a == 255, "light backdrop: {light_bg:?}");

    // Surfaces above the backdrop are translucent glass.
    for palette in [&dark, &light] {
        let panel = palette
            .tokens
            .get("background-floating")
            .expect("floating surface");
        assert!(
            panel.a < 255 && panel.a > 150,
            "translucent glass: {panel:?}"
        );
        // The lowest background stays opaque so nothing clears to the window.
        let lowest = palette
            .tokens
            .get("background-base-lowest")
            .expect("lowest background");
        assert_eq!(lowest.a, 255);
    }

    let accent = dark.tokens.get("brand-500").expect("accent");
    assert_eq!((accent.r, accent.g, accent.b), (0x0a, 0x84, 0xff));
    let light_accent = light.tokens.get("brand-500").expect("light accent");
    assert_eq!((light_accent.r, light_accent.g, light_accent.b), (0x00, 0x7a, 0xff));
}

#[test]
fn element_rules_are_valid_in_both_modes() {
    let elements = spec().elements();
    assert!(
        elements.problems.is_empty(),
        "problems: {:?}",
        elements
            .problems
            .iter()
            .map(|problem| format!("line {}: {}", problem.line, problem.why))
            .collect::<Vec<_>>()
    );
    assert!(!elements.dark.rules.is_empty());
    assert!(!elements.light.rules.is_empty());
    assert_eq!(elements.dark.rules.len(), elements.light.rules.len());
}
