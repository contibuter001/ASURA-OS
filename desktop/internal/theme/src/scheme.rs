use crate::theme::{clamp01, contrast, linearise, Colour, MINIMUM_CONTRAST};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt;

const PRIMARY: usize = 0;
const SECONDARY: usize = 1;
const TERTIARY: usize = 2;
const NEUTRAL: usize = 3;
const NEUTRAL_VARIANT: usize = 4;
const ERROR: usize = 5;
const PALETTE_NAMES: [&str; 6] = [
    "primary",
    "secondary",
    "tertiary",
    "neutral",
    "neutral_variant",
    "error",
];
const TONE_STOPS: [i32; 18] = [0, 5, 10, 15, 20, 25, 30, 35, 40, 50, 60, 70, 80, 90, 95, 98, 99, 100];
const ERROR_HUE: f64 = 35.0;
const ERROR_CHROMA: f64 = 74.0;

#[derive(Clone, Copy)]
struct HueChroma {
    turn: f64,
    chroma: f64,
}

#[derive(Clone, Copy)]
struct Role {
    name: &'static str,
    palette: usize,
    dark: f64,
    light: f64,
    kind: u8,
}

/// Lists every scheme accepted by [`generate`], alphabetically.
pub fn scheme_names() -> Vec<String> {
    [
        "content",
        "expressive",
        "fidelity",
        "fruit-salad",
        "monochrome",
        "neutral",
        "rainbow",
        "tonal-spot",
        "vibrant",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// Default scheme selected when [`Options::scheme`] is empty.
pub const DEFAULT_SCHEME: &str = "monochrome";

/// Options accepted by the Material scheme generator.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Options {
    /// Scheme name; an optional `scheme-` prefix is accepted.
    pub scheme: String,
    /// Contrast adjustment in -1..=1.
    pub contrast: f64,
    /// Matugen-compatible dark lightness adjustment.
    pub lightness_dark: f64,
    /// Matugen-compatible light lightness adjustment.
    pub lightness_light: f64,
}

/// A generated Material scheme with every role in both modes.
#[derive(Clone, Debug)]
pub struct Scheme {
    pub name: String,
    pub source: Colour,
    pub dark: BTreeMap<String, Colour>,
    pub light: BTreeMap<String, Colour>,
    ramps: [Vec<Colour>; 6],
}

/// Builds a Material role palette from a seed colour.
pub fn generate(seed: Colour, options: Options) -> Result<Scheme, String> {
    let mut name = options.scheme.strip_prefix("scheme-").unwrap_or(&options.scheme);
    if name.is_empty() {
        name = DEFAULT_SCHEME;
    }
    let build = match name {
        "monochrome" => scheme_monochrome,
        "tonal-spot" => scheme_tonal_spot,
        "neutral" => scheme_neutral,
        "vibrant" => scheme_vibrant,
        "expressive" => scheme_expressive,
        "fruit-salad" => scheme_fruit_salad,
        "rainbow" => scheme_rainbow,
        "fidelity" => scheme_fidelity,
        "content" => scheme_content,
        _ => {
            return Err(format!(
                "unknown scheme {:?} (want one of {})",
                options.scheme,
                scheme_names().join(", ")
            ));
        }
    };

    let (_, seed_chroma, seed_hue) = lch(seed);
    let mut palettes = [HueChroma { turn: 0.0, chroma: 0.0 }; 6];
    if seed_chroma >= 4.0 {
        palettes[..5].copy_from_slice(&build(seed_chroma));
    }
    palettes[ERROR] = HueChroma {
        turn: 0.0,
        chroma: ERROR_CHROMA,
    };
    let hue_of = |index: usize| {
        if index == ERROR {
            ERROR_HUE
        } else {
            seed_hue + palettes[index].turn
        }
    };

    let mut scheme = Scheme {
        name: name.to_owned(),
        source: seed,
        dark: BTreeMap::new(),
        light: BTreeMap::new(),
        ramps: std::array::from_fn(|_| Vec::with_capacity(TONE_STOPS.len())),
    };
    for role in roles() {
        let palette = palettes[role.palette];
        scheme.dark.insert(
            role.name.to_owned(),
            tone_colour(
                hue_of(role.palette),
                palette.chroma,
                adjust_tone(role.dark, role.kind, true, options.contrast),
            ),
        );
        scheme.light.insert(
            role.name.to_owned(),
            tone_colour(
                hue_of(role.palette),
                palette.chroma,
                adjust_tone(role.light, role.kind, false, options.contrast),
            ),
        );
    }
    for index in 0..palettes.len() {
        for tone in TONE_STOPS {
            scheme.ramps[index].push(tone_colour(
                hue_of(index),
                palettes[index].chroma,
                f64::from(tone),
            ));
        }
    }
    for colour in scheme.dark.values_mut() {
        *colour = lightness(*colour, options.lightness_dark, true);
    }
    for colour in scheme.light.values_mut() {
        *colour = lightness(*colour, options.lightness_light, false);
    }
    scheme.dark.insert("source_color".into(), seed);
    scheme.light.insert("source_color".into(), seed);
    Ok(scheme)
}

impl Scheme {
    /// Creates the JSON shape printed by `matugen --json hex`.
    pub fn matugen(&self, dark: bool) -> Value {
        let mut colors = Map::new();
        for (name, dark_colour) in &self.dark {
            let light_colour = self.light[name];
            let default_colour = if dark { *dark_colour } else { light_colour };
            colors.insert(
                name.clone(),
                json!({
                    "dark": {"color": dark_colour.hex()},
                    "light": {"color": light_colour.hex()},
                    "default": {"color": default_colour.hex()}
                }),
            );
        }
        let mut palettes = Map::new();
        for (index, ramp) in self.ramps.iter().enumerate() {
            let mut tones = Map::new();
            for (tone, colour) in TONE_STOPS.iter().zip(ramp) {
                tones.insert(tone.to_string(), json!({"color": colour.hex()}));
            }
            palettes.insert(PALETTE_NAMES[index].to_owned(), Value::Object(tones));
        }
        json!({
            "colors": colors,
            "palettes": palettes,
            "mode": if dark { "dark" } else { "light" },
            "is_dark_mode": dark,
            "scheme": format!("scheme-{}", self.name)
        })
    }

    /// Returns one mode's roles as role names to `#rrggbb` strings.
    pub fn flat(&self, dark: bool) -> BTreeMap<String, String> {
        let source = if dark { &self.dark } else { &self.light };
        source
            .iter()
            .map(|(name, colour)| (name.clone(), colour.hex()))
            .collect()
    }

    /// Returns camelCase palette ramp names and tone-to-hex values.
    pub fn tones(&self) -> BTreeMap<String, BTreeMap<String, String>> {
        let mut output = BTreeMap::new();
        for (index, ramp) in self.ramps.iter().enumerate() {
            let name = if PALETTE_NAMES[index] == "neutral_variant" {
                "neutralVariant"
            } else {
                PALETTE_NAMES[index]
            };
            let tones = TONE_STOPS
                .iter()
                .zip(ramp)
                .map(|(tone, colour)| (tone.to_string(), colour.hex()))
                .collect();
            output.insert(name.to_owned(), tones);
        }
        output
    }
}

/// Converts Material roles to colors.json base16 and shell role keys.
pub fn shell_colors(palette: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let pick = |key: &str, fallback: &str| {
        palette
            .get(key)
            .filter(|value| !value.is_empty())
            .cloned()
            .unwrap_or_else(|| fallback.to_owned())
    };
    let background = pick("surface", &pick("background", "#121212"));
    let foreground = pick("on_surface", &pick("on_background", "#e6e6e6"));
    let primary = pick("primary", "#a8c7fa");
    let secondary = pick("secondary", "#7cacf8");
    let tertiary = pick("tertiary", "#ffb4a9");
    let error = pick("error", "#ffb4ab");
    let outline = pick("outline", "#8e918f");
    let mut output = BTreeMap::from([
        ("background".into(), background.clone()),
        ("foreground".into(), foreground.clone()),
        ("cursor".into(), foreground.clone()),
        ("color0".into(), background),
        ("color1".into(), error.clone()),
        ("color2".into(), primary.clone()),
        ("color3".into(), tertiary.clone()),
        ("color4".into(), secondary.clone()),
        ("color5".into(), primary.clone()),
        ("color6".into(), tertiary.clone()),
        ("color7".into(), foreground.clone()),
        ("color8".into(), outline.clone()),
        ("color9".into(), error),
        ("color10".into(), primary.clone()),
        ("color11".into(), tertiary),
        ("color12".into(), secondary),
        ("color13".into(), primary),
        ("color14".into(), outline),
        (
            "color15".into(),
            pick("on_primary_container", &foreground),
        ),
    ]);
    for &(source, target) in shell_role_keys() {
        if let Some(value) = palette.get(source).filter(|value| !value.is_empty()) {
            output.insert(target.to_owned(), value.clone());
        }
    }
    output
}

/// Reports shell role pairs that fail their text or shape contrast threshold.
pub fn check_roles(palette: &BTreeMap<String, Colour>) -> Vec<String> {
    let pairs = [
        ("onSurface", "surface", MINIMUM_CONTRAST),
        ("onSurfaceVariant", "surface", MINIMUM_CONTRAST),
        ("onPrimary", "primary", MINIMUM_CONTRAST),
        ("onSecondary", "secondary", MINIMUM_CONTRAST),
        ("onTertiary", "tertiary", MINIMUM_CONTRAST),
        ("onError", "error", MINIMUM_CONTRAST),
        ("onPrimaryContainer", "primaryContainer", MINIMUM_CONTRAST),
        ("onSecondaryContainer", "secondaryContainer", MINIMUM_CONTRAST),
        ("onTertiaryContainer", "tertiaryContainer", MINIMUM_CONTRAST),
        ("onErrorContainer", "errorContainer", MINIMUM_CONTRAST),
        ("inverseOnSurface", "inverseSurface", MINIMUM_CONTRAST),
        ("primary", "surface", 3.0),
        ("outline", "surface", 3.0),
    ];
    let mut problems = Vec::new();
    for (foreground_name, background_name, minimum) in pairs {
        let (Some(foreground), Some(background)) =
            (palette.get(foreground_name), palette.get(background_name))
        else {
            problems.push(format!("{foreground_name} on {background_name}: a role is missing"));
            continue;
        };
        let ratio = contrast(*foreground, *background);
        if ratio < minimum {
            problems.push(format!(
                "{foreground_name} on {background_name} is {ratio:.2}:1, below the {minimum:.1}:1 required ({} on {})",
                foreground.hex(),
                background.hex()
            ));
        }
    }
    problems
}

fn scheme_monochrome(_: f64) -> [HueChroma; 5] {
    [HueChroma { turn: 0.0, chroma: 0.0 }; 5]
}

fn scheme_tonal_spot(_: f64) -> [HueChroma; 5] {
    [hc(0.0, 36.0), hc(0.0, 16.0), hc(60.0, 24.0), hc(0.0, 6.0), hc(0.0, 8.0)]
}

fn scheme_neutral(_: f64) -> [HueChroma; 5] {
    [hc(0.0, 12.0), hc(0.0, 8.0), hc(0.0, 16.0), hc(0.0, 2.0), hc(0.0, 2.0)]
}

fn scheme_vibrant(_: f64) -> [HueChroma; 5] {
    [hc(0.0, 200.0), hc(15.0, 24.0), hc(30.0, 32.0), hc(0.0, 10.0), hc(0.0, 10.0)]
}

fn scheme_expressive(_: f64) -> [HueChroma; 5] {
    [hc(240.0, 40.0), hc(60.0, 24.0), hc(120.0, 32.0), hc(15.0, 8.0), hc(15.0, 12.0)]
}

fn scheme_fruit_salad(_: f64) -> [HueChroma; 5] {
    [hc(-50.0, 48.0), hc(-50.0, 36.0), hc(0.0, 36.0), hc(0.0, 10.0), hc(0.0, 16.0)]
}

fn scheme_rainbow(_: f64) -> [HueChroma; 5] {
    [hc(0.0, 48.0), hc(0.0, 16.0), hc(60.0, 24.0), hc(0.0, 0.0), hc(0.0, 0.0)]
}

fn scheme_fidelity(chroma: f64) -> [HueChroma; 5] {
    [
        hc(0.0, chroma),
        hc(0.0, (chroma - 32.0).max(chroma * 0.5)),
        hc(180.0, chroma),
        hc(0.0, chroma / 8.0),
        hc(0.0, chroma / 8.0 + 4.0),
    ]
}

fn scheme_content(chroma: f64) -> [HueChroma; 5] {
    [
        hc(0.0, chroma),
        hc(0.0, (chroma - 32.0).max(chroma * 0.5)),
        hc(45.0, chroma),
        hc(0.0, chroma / 8.0),
        hc(0.0, chroma / 8.0 + 4.0),
    ]
}

const fn hc(turn: f64, chroma: f64) -> HueChroma {
    HueChroma { turn, chroma }
}

fn roles() -> Vec<Role> {
    let mut result = Vec::new();
    for (index, name) in ["primary", "secondary", "tertiary"].into_iter().enumerate() {
        let fixed = match index {
            0 => [
                Role { name: "primary", palette: PRIMARY, dark: 80.0, light: 40.0, kind: b'f' },
                Role { name: "on_primary", palette: PRIMARY, dark: 20.0, light: 100.0, kind: 0 },
                Role { name: "primary_container", palette: PRIMARY, dark: 30.0, light: 90.0, kind: 0 },
                Role { name: "on_primary_container", palette: PRIMARY, dark: 90.0, light: 10.0, kind: 0 },
                Role { name: "primary_fixed", palette: PRIMARY, dark: 90.0, light: 90.0, kind: 0 },
                Role { name: "primary_fixed_dim", palette: PRIMARY, dark: 80.0, light: 80.0, kind: 0 },
                Role { name: "on_primary_fixed", palette: PRIMARY, dark: 10.0, light: 10.0, kind: 0 },
                Role { name: "on_primary_fixed_variant", palette: PRIMARY, dark: 30.0, light: 30.0, kind: 0 },
            ],
            1 => [
                Role { name: "secondary", palette: SECONDARY, dark: 80.0, light: 40.0, kind: b'f' },
                Role { name: "on_secondary", palette: SECONDARY, dark: 20.0, light: 100.0, kind: 0 },
                Role { name: "secondary_container", palette: SECONDARY, dark: 30.0, light: 90.0, kind: 0 },
                Role { name: "on_secondary_container", palette: SECONDARY, dark: 90.0, light: 10.0, kind: 0 },
                Role { name: "secondary_fixed", palette: SECONDARY, dark: 90.0, light: 90.0, kind: 0 },
                Role { name: "secondary_fixed_dim", palette: SECONDARY, dark: 80.0, light: 80.0, kind: 0 },
                Role { name: "on_secondary_fixed", palette: SECONDARY, dark: 10.0, light: 10.0, kind: 0 },
                Role { name: "on_secondary_fixed_variant", palette: SECONDARY, dark: 30.0, light: 30.0, kind: 0 },
            ],
            _ => [
                Role { name: "tertiary", palette: TERTIARY, dark: 80.0, light: 40.0, kind: b'f' },
                Role { name: "on_tertiary", palette: TERTIARY, dark: 20.0, light: 100.0, kind: 0 },
                Role { name: "tertiary_container", palette: TERTIARY, dark: 30.0, light: 90.0, kind: 0 },
                Role { name: "on_tertiary_container", palette: TERTIARY, dark: 90.0, light: 10.0, kind: 0 },
                Role { name: "tertiary_fixed", palette: TERTIARY, dark: 90.0, light: 90.0, kind: 0 },
                Role { name: "tertiary_fixed_dim", palette: TERTIARY, dark: 80.0, light: 80.0, kind: 0 },
                Role { name: "on_tertiary_fixed", palette: TERTIARY, dark: 10.0, light: 10.0, kind: 0 },
                Role { name: "on_tertiary_fixed_variant", palette: TERTIARY, dark: 30.0, light: 30.0, kind: 0 },
            ],
        };
        result.extend(fixed);
        let _ = name;
    }
    result.extend([
        Role { name: "inverse_primary", palette: PRIMARY, dark: 40.0, light: 80.0, kind: 0 },
        Role { name: "surface_tint", palette: PRIMARY, dark: 80.0, light: 40.0, kind: b'f' },
        Role { name: "error", palette: ERROR, dark: 80.0, light: 40.0, kind: b'f' },
        Role { name: "on_error", palette: ERROR, dark: 20.0, light: 100.0, kind: 0 },
        Role { name: "error_container", palette: ERROR, dark: 30.0, light: 90.0, kind: 0 },
        Role { name: "on_error_container", palette: ERROR, dark: 90.0, light: 10.0, kind: 0 },
        Role { name: "background", palette: NEUTRAL, dark: 6.0, light: 98.0, kind: b's' },
        Role { name: "on_background", palette: NEUTRAL, dark: 90.0, light: 10.0, kind: b'f' },
        Role { name: "surface", palette: NEUTRAL, dark: 6.0, light: 98.0, kind: b's' },
        Role { name: "surface_dim", palette: NEUTRAL, dark: 6.0, light: 87.0, kind: b's' },
        Role { name: "surface_bright", palette: NEUTRAL, dark: 24.0, light: 98.0, kind: b's' },
        Role { name: "surface_container_lowest", palette: NEUTRAL, dark: 4.0, light: 100.0, kind: b's' },
        Role { name: "surface_container_low", palette: NEUTRAL, dark: 10.0, light: 96.0, kind: b's' },
        Role { name: "surface_container", palette: NEUTRAL, dark: 12.0, light: 94.0, kind: b's' },
        Role { name: "surface_container_high", palette: NEUTRAL, dark: 17.0, light: 92.0, kind: b's' },
        Role { name: "surface_container_highest", palette: NEUTRAL, dark: 22.0, light: 90.0, kind: b's' },
        Role { name: "surface_variant", palette: NEUTRAL_VARIANT, dark: 30.0, light: 90.0, kind: b's' },
        Role { name: "on_surface", palette: NEUTRAL, dark: 90.0, light: 10.0, kind: b'f' },
        Role { name: "on_surface_variant", palette: NEUTRAL_VARIANT, dark: 80.0, light: 30.0, kind: b'f' },
        Role { name: "outline", palette: NEUTRAL_VARIANT, dark: 60.0, light: 50.0, kind: b'f' },
        Role { name: "outline_variant", palette: NEUTRAL_VARIANT, dark: 30.0, light: 80.0, kind: b'f' },
        Role { name: "inverse_surface", palette: NEUTRAL, dark: 90.0, light: 20.0, kind: 0 },
        Role { name: "inverse_on_surface", palette: NEUTRAL, dark: 20.0, light: 95.0, kind: 0 },
        Role { name: "shadow", palette: NEUTRAL, dark: 0.0, light: 0.0, kind: 0 },
        Role { name: "scrim", palette: NEUTRAL, dark: 0.0, light: 0.0, kind: 0 },
    ]);
    result
}

fn adjust_tone(tone: f64, kind: u8, dark: bool, contrast_value: f64) -> f64 {
    if contrast_value == 0.0 || kind == 0 {
        return tone;
    }
    if contrast_value < 0.0 {
        return tone + -contrast_value * 0.35 * (50.0 - tone);
    }
    let mut edge = 0.0;
    if (kind == b's') == !dark {
        edge = 100.0;
    }
    tone + contrast_value * 0.5 * (edge - tone)
}

fn lightness(colour: Colour, amount: f64, dark: bool) -> Colour {
    if amount == 0.0 {
        return colour;
    }
    let r = (colour.r * 255.0).round();
    let g = (colour.g * 255.0).round();
    let b = (colour.b * 255.0).round();
    let mean = (r + g + b) / 3.0;
    if mean == 0.0 {
        return colour;
    }
    let mut adjustment = 1.0 + amount;
    if dark {
        adjustment = (mean / 255.0 * (1.0 - amount) + amount) / mean * 255.0;
    }
    let scale = |value: f64| (value * adjustment).clamp(0.0, 255.0).trunc() / 255.0;
    Colour::new(scale(r), scale(g), scale(b))
}

fn shell_role_keys() -> &'static [(&'static str, &'static str)] {
    &[
        ("surface", "surface"),
        ("surface_variant", "surfaceVariant"),
        ("surface_container_lowest", "surfaceContainerLowest"),
        ("surface_container_low", "surfaceContainerLow"),
        ("surface_container", "surfaceContainer"),
        ("surface_container_high", "surfaceContainerHigh"),
        ("surface_container_highest", "surfaceContainerHighest"),
        ("inverse_surface", "inverseSurface"),
        ("inverse_on_surface", "inverseOnSurface"),
        ("surface_tint", "surfaceTint"),
        ("primary", "primary"),
        ("primary_container", "primaryContainer"),
        ("secondary", "secondary"),
        ("secondary_container", "secondaryContainer"),
        ("tertiary", "tertiary"),
        ("tertiary_container", "tertiaryContainer"),
        ("error", "error"),
        ("error_container", "errorContainer"),
        ("outline", "outline"),
        ("outline_variant", "outlineVariant"),
        ("on_surface", "onSurface"),
        ("on_surface_variant", "onSurfaceVariant"),
        ("on_primary", "onPrimary"),
        ("on_primary_container", "onPrimaryContainer"),
        ("on_secondary", "onSecondary"),
        ("on_secondary_container", "onSecondaryContainer"),
        ("on_tertiary", "onTertiary"),
        ("on_tertiary_container", "onTertiaryContainer"),
        ("on_error", "onError"),
        ("on_error_container", "onErrorContainer"),
        ("shadow", "shadow"),
        ("scrim", "scrim"),
    ]
}

pub(crate) fn lch(colour: Colour) -> (f64, f64, f64) {
    let r = linearise(colour.r);
    let g = linearise(colour.g);
    let b = linearise(colour.b);
    let x = (0.4124564 * r + 0.3575761 * g + 0.1804375 * b) / 0.95047;
    let y = 0.2126729 * r + 0.7151522 * g + 0.0721750 * b;
    let z = (0.0193339 * r + 0.1191920 * g + 0.9503041 * b) / 1.08883;
    let f = |value: f64| {
        if value > 216.0 / 24389.0 {
            value.cbrt()
        } else {
            (24389.0 / 27.0 * value + 16.0) / 116.0
        }
    };
    let (fx, fy, fz) = (f(x), f(y), f(z));
    let a = 500.0 * (fx - fy);
    let bb = 200.0 * (fy - fz);
    let mut hue = bb.atan2(a) * 180.0 / PI;
    if hue < 0.0 {
        hue += 360.0;
    }
    (116.0 * fy - 16.0, a.hypot(bb), hue)
}

fn tone_colour(hue: f64, chroma: f64, tone: f64) -> Colour {
    if tone <= 0.0 {
        return Colour::default();
    }
    if tone >= 100.0 {
        return Colour::new(1.0, 1.0, 1.0);
    }
    let lab_inverse = |value: f64| {
        let cube = value * value * value;
        if cube > 216.0 / 24389.0 {
            cube
        } else {
            (116.0 * value - 16.0) / (24389.0 / 27.0)
        }
    };
    if chroma < 1e-6 {
        let value = encode(lab_inverse((tone + 16.0) / 116.0));
        return Colour::new(value, value, value);
    }
    let h = hue * PI / 180.0;
    let at = |c: f64| {
        let fy = (tone + 16.0) / 116.0;
        let x = 0.95047 * lab_inverse(fy + c * h.cos() / 500.0);
        let y = lab_inverse(fy);
        let z = 1.08883 * lab_inverse(fy - c * h.sin() / 200.0);
        let r = 3.2404542 * x - 1.5371385 * y - 0.4985314 * z;
        let g = -0.9692660 * x + 1.8760108 * y + 0.0415560 * z;
        let b = 0.0556434 * x - 0.2040259 * y + 1.0572252 * z;
        let fits = [-1e-4, 1.0001];
        (
            r,
            g,
            b,
            r >= fits[0]
                && r <= fits[1]
                && g >= fits[0]
                && g <= fits[1]
                && b >= fits[0]
                && b <= fits[1],
        )
    };
    let (mut r, mut g, mut b, fits) = at(chroma);
    if !fits {
        let (mut low, mut high) = (0.0, chroma);
        for _ in 0..24 {
            let middle = (low + high) / 2.0;
            if at(middle).3 {
                low = middle;
            } else {
                high = middle;
            }
        }
        (r, g, b, _) = at(low);
    }
    Colour::new(encode(clamp01(r)), encode(clamp01(g)), encode(clamp01(b)))
}

fn encode(value: f64) -> f64 {
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

impl fmt::Display for Scheme {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "scheme-{}", self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::parse_hex;
    use serde_json::to_vec;

    #[test]
    fn every_scheme_is_readable_and_reproducible() {
        let seed = Colour::new(0.26, 0.52, 0.96);
        for name in scheme_names() {
            for contrast_value in [0.0, 1.0] {
                let options = Options {
                    scheme: format!("scheme-{name}"),
                    contrast: contrast_value,
                    ..Options::default()
                };
                let first = generate(seed, options.clone()).unwrap();
                let second = generate(seed, options).unwrap();
                assert_eq!(to_vec(&first.matugen(true)).unwrap(), to_vec(&second.matugen(true)).unwrap(), "{name}");

                for dark in [true, false] {
                    let palette: BTreeMap<String, Colour> = shell_colors(&first.flat(dark))
                        .into_iter()
                        .map(|(key, hex)| (key.clone(), parse_hex(&hex).unwrap_or_else(|error| panic!("{name}: {key} = {hex:?}: {error}"))))
                        .collect();
                    let problems = check_roles(&palette);
                    assert!(problems.is_empty(), "{name} contrast {contrast_value} dark={dark}: {problems:?}");
                }
            }
        }
    }

    #[test]
    fn monochrome_has_no_hue_but_error() {
        let scheme = generate(Colour::new(0.9, 0.3, 0.1), Options::default()).unwrap();
        for mode in [&scheme.dark, &scheme.light] {
            for (name, colour) in mode {
                let hex = colour.hex();
                let grey = hex[1..3] == hex[3..5] && hex[3..5] == hex[5..7];
                if name.contains("error") {
                    if name == "error" {
                        assert!(colour.r > colour.g, "error {hex} is not red");
                    }
                } else if name != "source_color" {
                    assert!(grey, "{name} = {hex} is not grey");
                }
            }
        }
    }
}
