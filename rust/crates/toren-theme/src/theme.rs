use crate::scheme::lch;
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};
use std::cmp::Ordering;
use std::collections::HashMap;
use std::error::Error;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Cursor, Seek};
use std::path::{Path, PathBuf};
use std::process::Command;

/// An sRGB colour with components in the inclusive range 0..=1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Colour {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

impl Colour {
    pub const fn new(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b }
    }

    /// Formats the colour as lowercase `#rrggbb`.
    pub fn hex(self) -> String {
        format!(
            "#{:02x}{:02x}{:02x}",
            (clamp01(self.r) * 255.0 + 0.5) as u8,
            (clamp01(self.g) * 255.0 + 0.5) as u8,
            (clamp01(self.b) * 255.0 + 0.5) as u8
        )
    }
}

impl Serialize for Colour {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.hex())
    }
}

impl<'de> Deserialize<'de> for Colour {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = serde_json::Value::deserialize(deserializer)?;
        if let Some(hex) = value.as_str() {
            return parse_hex(hex).map_err(de::Error::custom);
        }
        if let Some(object) = value.as_object() {
            let component = |upper: &str, lower: &str| {
                object
                    .get(upper)
                    .or_else(|| object.get(lower))
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0)
            };
            return Ok(Self::new(
                component("R", "r"),
                component("G", "g"),
                component("B", "b"),
            ));
        }
        Err(de::Error::custom("colour must be a hex string or RGB object"))
    }
}

/// Parses the `#rgb` and `#rrggbb` forms accepted by the shell.
pub fn parse_hex(value: &str) -> Result<Colour, String> {
    let mut digits = value.strip_prefix('#').unwrap_or(value).to_owned();
    if digits.len() == 3 {
        let chars: Vec<char> = digits.chars().collect();
        digits = chars.iter().flat_map(|ch| [*ch, *ch]).collect();
    }
    if digits.len() != 6 || !digits.is_ascii() {
        return Err(format!("colour {value:?} is not #rgb or #rrggbb"));
    }
    let channel = |i: usize| -> Result<f64, String> {
        u8::from_str_radix(&digits[i * 2..i * 2 + 2], 16)
            .map(|v| f64::from(v) / 255.0)
            .map_err(|e| format!("colour {value:?}: {e}"))
    };
    Ok(Colour::new(channel(0)?, channel(1)?, channel(2)?))
}

/// The palette extracted from a wallpaper and read by the shell.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Palette {
    pub source: String,
    pub background: Colour,
    pub surface: Colour,
    pub text: Colour,
    pub text_dim: Colour,
    pub border: Colour,
    pub accent: Colour,
    pub on_accent: Colour,
    #[serde(skip)]
    pub ranked: Vec<Colour>,
    pub luminance: f64,
}

impl Palette {
    /// Whether the source image's mean luminance selects a dark scheme.
    pub fn is_dark(&self) -> bool {
        self.luminance < DARK_BELOW
    }

    /// Returns every text and accent pair below its required contrast ratio.
    pub fn check(&self) -> Vec<String> {
        let pairs = [
            ("text on background", self.text, self.background, MINIMUM_CONTRAST),
            ("text on surface", self.text, self.surface, MINIMUM_CONTRAST),
            (
                "dim text on background",
                self.text_dim,
                self.background,
                MINIMUM_CONTRAST,
            ),
            (
                "on-accent on accent",
                self.on_accent,
                self.accent,
                MINIMUM_CONTRAST,
            ),
            ("accent on background", self.accent, self.background, 3.0),
        ];
        pairs
            .into_iter()
            .filter_map(|(name, foreground, background, minimum)| {
                let ratio = contrast(foreground, background);
                (ratio < minimum).then(|| {
                    format!(
                        "{name} is {ratio:.2}:1, below the {minimum:.1}:1 required ({} on {})",
                        foreground.hex(),
                        background.hex()
                    )
                })
            })
            .collect()
    }
}

/// WCAG AA's minimum contrast ratio for text.
pub const MINIMUM_CONTRAST: f64 = 4.5;
const DARK_BELOW: f64 = 0.35;
const MAX_SAMPLES: usize = 24_000;

#[derive(Debug)]
struct Raster {
    width: usize,
    height: usize,
    pixels: Vec<Colour>,
}

/// Extracts a readable palette from an image file.
///
/// PNG is decoded directly. Other image formats are passed through ffmpeg when
/// it is installed, matching the Go implementation's fallback for formats not
/// handled by its built-in decoders.
pub fn extract(path: impl AsRef<Path>) -> Result<Palette, Box<dyn Error + Send + Sync>> {
    let path = path.as_ref();
    let file = File::open(path)?;
    let decoded = decode_png(BufReader::new(file));
    let raster = match decoded {
        Ok(raster) => raster,
        Err(decode_error) => match decode_with_gdk(path).or_else(|_| decode_with_ffmpeg(path)) {
            Ok(raster) => raster,
            Err(ffmpeg_error) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if ffmpeg_error.kind() == io::ErrorKind::NotFound {
                    return Err(format!(
                        "{name}: {decode_error} (install ffmpeg to read this format)"
                    )
                    .into());
                }
                return Err(format!("{name}: {decode_error}").into());
            }
        },
    };
    if raster.width == 0 || raster.height == 0 {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name} has no pixels").into());
    }

    let pixel_count = raster.width.saturating_mul(raster.height);
    let stride = if pixel_count > MAX_SAMPLES {
        ((pixel_count as f64 / MAX_SAMPLES as f64).sqrt().ceil() as usize).max(1)
    } else {
        1
    };
    let mut histogram: HashMap<u32, usize> = HashMap::new();
    let mut sum_luminance = 0.0;
    let mut count = 0.0;
    for y in (0..raster.height).step_by(stride) {
        for x in (0..raster.width).step_by(stride) {
            let colour = raster.pixels[y * raster.width + x];
            sum_luminance += relative_luminance(colour);
            count += 1.0;
            *histogram
                .entry(quantise(colour.r, colour.g, colour.b))
                .or_default() += 1;
        }
    }
    if count == 0.0 {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("{name} yielded no samples").into());
    }

    let mean = sum_luminance / count;
    let mut palette = Palette {
        source: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        luminance: round(mean, 4),
        ranked: rank_accents(&histogram, mean),
        background: Colour::default(),
        surface: Colour::default(),
        text: Colour::default(),
        text_dim: Colour::default(),
        border: Colour::default(),
        accent: Colour::default(),
        on_accent: Colour::default(),
    };
    palette.accent = palette.ranked[0];
    let dark = palette.is_dark();
    palette.background = background_for(mean, palette.accent, dark);
    palette.accent = ensure_contrast_min(palette.accent, palette.background, dark, 3.0);
    palette.on_accent = on_colour(palette.accent);
    palette.surface = surface_for(palette.background, dark);
    palette.text = readable_on(palette.background);
    palette.text_dim = dim(palette.text, palette.background);
    palette.border = border_between(palette.surface, palette.background, dark);
    Ok(palette)
}

fn decode_png<R: BufRead + Seek>(reader: R) -> Result<Raster, Box<dyn Error + Send + Sync>> {
    let decoder = png::Decoder::new(reader);
    let mut decoder = decoder;
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info()?;
    let mut buffer = vec![0; reader.output_buffer_size().ok_or("PNG output is too large")?];
    let info = reader.next_frame(&mut buffer)?;
    let bytes = &buffer[..info.buffer_size()];
    let (channels, has_alpha) = match info.color_type {
        png::ColorType::Grayscale => (1, false),
        png::ColorType::Rgb => (3, false),
        png::ColorType::GrayscaleAlpha => (2, true),
        png::ColorType::Rgba => (4, true),
        png::ColorType::Indexed => return Err("PNG palette was not expanded".into()),
    };
    let bytes_per_sample = match info.bit_depth {
        png::BitDepth::Eight => 1,
        png::BitDepth::Sixteen => 2,
        depth => return Err(format!("unsupported PNG bit depth {depth:?}").into()),
    };
    let pixel_bytes = channels * bytes_per_sample;
    let width = info.width as usize;
    let height = info.height as usize;
    let max = if bytes_per_sample == 1 { 255.0 } else { 65_535.0 };
    let sample = |slice: &[u8]| -> f64 {
        let value = if bytes_per_sample == 1 {
            u16::from(slice[0]) * 257
        } else {
            u16::from_be_bytes([slice[0], slice[1]])
        };
        f64::from(value) / 65_535.0
    };
    let mut pixels = Vec::with_capacity(width.saturating_mul(height));
    for pixel in bytes.chunks_exact(pixel_bytes) {
        let components: Vec<f64> = pixel
            .chunks_exact(bytes_per_sample)
            .map(sample)
            .collect();
        let (r, g, b, alpha) = match info.color_type {
            png::ColorType::Grayscale => (components[0], components[0], components[0], max / max),
            png::ColorType::Rgb => (components[0], components[1], components[2], max / max),
            png::ColorType::GrayscaleAlpha => (
                components[0],
                components[0],
                components[0],
                components[1],
            ),
            png::ColorType::Rgba => (
                components[0],
                components[1],
                components[2],
                components[3],
            ),
            png::ColorType::Indexed => unreachable!(),
        };
        let (r, g, b) = if has_alpha {
            (r * alpha, g * alpha, b * alpha)
        } else {
            (r, g, b)
        };
        pixels.push(Colour::new(r, g, b));
    }
    Ok(Raster {
        width,
        height,
        pixels,
    })
}

fn decode_with_ffmpeg(path: &Path) -> io::Result<Raster> {
    let frame = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            r"scale=min(iw\,2048):-2",
            "-f",
            "image2pipe",
            "-c:v",
            "png",
            "-",
        ])
        .output()?;
    if !frame.status.success() {
        return Err(io::Error::other("ffmpeg could not decode the image"));
    }
    decode_png(Cursor::new(frame.stdout)).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn decode_with_gdk(path: &Path) -> io::Result<Raster> {
    let pixbuf = gdk_pixbuf::Pixbuf::from_file(path)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let width = pixbuf.width() as usize;
    let height = pixbuf.height() as usize;
    let rowstride = pixbuf.rowstride() as usize;
    let channels = pixbuf.n_channels() as usize;
    let has_alpha = pixbuf.has_alpha();
    let pixels = pixbuf.read_pixel_bytes();
    let pixels = pixels.as_ref();
    let mut decoded = Vec::with_capacity(width.saturating_mul(height));
    for y in 0..height {
        for x in 0..width {
            let index = y * rowstride + x * channels;
            let r = f64::from(pixels[index]) / 255.0;
            let g = f64::from(pixels[index + 1]) / 255.0;
            let b = f64::from(pixels[index + 2]) / 255.0;
            let alpha = if has_alpha {
                f64::from(pixels[index + 3]) / 255.0
            } else {
                1.0
            };
            decoded.push(Colour::new(r * alpha, g * alpha, b * alpha));
        }
    }
    Ok(Raster {
        width,
        height,
        pixels: decoded,
    })
}

fn quantise(r: f64, g: f64, b: f64) -> u32 {
    const LEVELS: f64 = 32.0;
    let ri = (clamp01(r) * (LEVELS - 1.0)) as u32;
    let gi = (clamp01(g) * (LEVELS - 1.0)) as u32;
    let bi = (clamp01(b) * (LEVELS - 1.0)) as u32;
    (ri << 10) | (gi << 5) | bi
}

fn rank_accents(histogram: &HashMap<u32, usize>, mean_luminance: f64) -> Vec<Colour> {
    #[derive(Clone, Copy)]
    struct Candidate {
        colour: Colour,
        score: f64,
        key: u32,
    }
    let total: usize = histogram.values().sum();
    let mut candidates = Vec::new();
    for (&key, &count) in histogram {
        let red = f64::from((key >> 10) & 31) / 31.0;
        let green = f64::from((key >> 5) & 31) / 31.0;
        let blue = f64::from(key & 31) / 31.0;
        let colour = Colour::new(red, green, blue);
        let luminance = relative_luminance(colour);
        let chroma = max_of(&[red, green, blue]) - min_of(&[red, green, blue]);
        let mid_tone = 1.0 - (luminance - 0.5).abs() * 2.0;
        let brightness_bias = 0.75 + 0.25 * mid_tone;
        let population = count as f64 / total as f64;
        let score = chroma * mid_tone * brightness_bias * (0.5 + 0.5 * population.sqrt());
        if !(0.08..=0.92).contains(&luminance) {
            continue;
        }
        candidates.push(Candidate { colour, score, key });
    }
    if candidates.is_empty() {
        return if mean_luminance >= 0.5 {
            vec![Colour::new(0.15, 0.15, 0.18)]
        } else {
            vec![Colour::new(0.62, 0.62, 0.62)]
        };
    }
    candidates.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(Ordering::Equal)
            .then_with(|| a.key.cmp(&b.key))
    });
    let mut ranked = Vec::new();
    let mut hues: Vec<f64> = Vec::new();
    'candidate: for candidate in candidates {
        let (_, _, hue) = lch(candidate.colour);
        for &seen in &hues {
            let delta = (hue - seen).abs();
            if delta.min(360.0 - delta) < 30.0 {
                continue 'candidate;
            }
        }
        ranked.push(candidate.colour);
        hues.push(hue);
        if ranked.len() == 5 {
            break;
        }
    }
    ranked
}

fn background_for(_mean_luminance: f64, accent: Colour, dark: bool) -> Colour {
    if dark {
        Colour::new(
            0.055 + 0.05 * accent.r,
            0.060 + 0.05 * accent.g,
            0.075 + 0.05 * accent.b,
        )
    } else {
        Colour::new(
            0.965 - 0.04 * accent.r,
            0.955 - 0.04 * accent.g,
            0.975 - 0.04 * accent.b,
        )
    }
}

fn surface_for(background: Colour, dark: bool) -> Colour {
    let delta = if dark { 0.045 } else { -0.035 };
    Colour::new(
        clamp01(background.r + delta),
        clamp01(background.g + delta),
        clamp01(background.b + delta),
    )
}

fn readable_on(background: Colour) -> Colour {
    let dark = Colour::new(0.055, 0.058, 0.065);
    let light = Colour::new(0.96, 0.96, 0.97);
    if contrast(dark, background) >= contrast(light, background) {
        ensure_contrast(dark, background, false)
    } else {
        ensure_contrast(light, background, true)
    }
}

fn on_colour(accent: Colour) -> Colour {
    let dark = Colour::new(0.03, 0.03, 0.04);
    let light = Colour::new(0.99, 0.99, 1.0);
    if contrast(dark, accent) >= contrast(light, accent) {
        ensure_contrast(dark, accent, false)
    } else {
        ensure_contrast(light, accent, true)
    }
}

fn ensure_contrast(foreground: Colour, background: Colour, light: bool) -> Colour {
    ensure_contrast_min(foreground, background, light, MINIMUM_CONTRAST)
}

fn ensure_contrast_min(
    foreground: Colour,
    background: Colour,
    light: bool,
    minimum: f64,
) -> Colour {
    let mut candidate = foreground;
    for _ in 0..24 {
        if contrast(candidate, background) >= minimum {
            return candidate;
        }
        let step = if light { 0.04 } else { -0.04 };
        candidate = Colour::new(
            clamp01(candidate.r + step),
            clamp01(candidate.g + step),
            clamp01(candidate.b + step),
        );
    }
    if light {
        Colour::new(1.0, 1.0, 1.0)
    } else {
        Colour::default()
    }
}

fn dim(text: Colour, background: Colour) -> Colour {
    let text_luminance = relative_luminance(text);
    let background_luminance = relative_luminance(background);
    let step = if text_luminance < background_luminance {
        0.05
    } else {
        -0.05
    };
    let mut candidate = Colour::new(
        clamp01(text.r + step),
        clamp01(text.g + step),
        clamp01(text.b + step),
    );
    for _ in 0..24 {
        if contrast(candidate, background) >= MINIMUM_CONTRAST {
            return candidate;
        }
        candidate = Colour::new(
            clamp01(candidate.r + step),
            clamp01(candidate.g + step),
            clamp01(candidate.b + step),
        );
    }
    text
}

fn border_between(surface: Colour, background: Colour, dark: bool) -> Colour {
    let mut delta = if dark { 0.03 } else { -0.025 };
    let mut candidate = Colour::new(
        clamp01(surface.r + delta),
        clamp01(surface.g + delta),
        clamp01(surface.b + delta),
    );
    while contrast(candidate, background) < 1.15 && delta > 0.0 {
        delta *= 1.6;
        candidate = Colour::new(
            clamp01(surface.r + delta),
            clamp01(surface.g + delta),
            clamp01(surface.b + delta),
        );
    }
    candidate
}

/// Calculates the WCAG 2.1 relative contrast ratio between two colours.
pub fn contrast(a: Colour, b: Colour) -> f64 {
    let mut la = relative_luminance(a);
    let mut lb = relative_luminance(b);
    if la < lb {
        std::mem::swap(&mut la, &mut lb);
    }
    (la + 0.05) / (lb + 0.05)
}

/// Calculates WCAG relative luminance in linear light.
pub fn relative_luminance(colour: Colour) -> f64 {
    0.2126 * linearise(colour.r) + 0.7152 * linearise(colour.g) + 0.0722 * linearise(colour.b)
}

pub(crate) fn linearise(mut channel: f64) -> f64 {
    channel = clamp01(channel);
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

/// Saves a JSON document atomically, with the shell's two-space formatting.
pub fn write(path: impl AsRef<Path>, document: &impl Serialize) -> Result<(), Box<dyn Error + Send + Sync>> {
    let path = path.as_ref();
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut body = serde_json::to_vec_pretty(document)?;
    body.push(b'\n');
    let tmp = append_suffix(path, ".tmp");
    fs::write(&tmp, body)?;
    if let Err(error) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(error.into());
    }
    Ok(())
}

/// Loads a shell palette, accepting both hex strings and legacy RGB objects.
pub fn load(path: impl AsRef<Path>) -> Result<HashMap<String, Colour>, Box<dyn Error + Send + Sync>> {
    let path = path.as_ref();
    let body = fs::read(path)?;
    serde_json::from_slice(&body).map_err(|error| {
        let name = path.display();
        format!("{name}: {error}").into()
    })
}

fn append_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

pub(crate) fn clamp01(value: f64) -> f64 {
    if value < 0.0 {
        0.0
    } else if value > 1.0 {
        1.0
    } else {
        value
    }
}

fn max_of(values: &[f64]) -> f64 {
    values.iter().copied().fold(f64::NEG_INFINITY, f64::max)
}

fn min_of(values: &[f64]) -> f64 {
    values.iter().copied().fold(f64::INFINITY, f64::min)
}

fn round(value: f64, places: i32) -> f64 {
    let factor = 10_f64.powi(places);
    (value * factor).round() / factor
}

impl fmt::Display for Colour {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.hex())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicUsize = AtomicUsize::new(0);
            loop {
                let path = std::env::temp_dir().join(format!(
                    "toren-theme-test-{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
                match fs::create_dir(&path) {
                    Ok(()) => return Self(path),
                    Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("create temp directory: {error}"),
                }
            }
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_image(path: &Path, width: usize, height: usize, rgba: [u8; 4]) {
        let mut pixels = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            pixels.extend_from_slice(&rgba);
        }
        write_png(path, width, height, &pixels);
    }

    fn write_mixed(path: &Path, width: usize, height: usize, base: [u8; 4], patch: [u8; 4]) {
        let mut pixels = Vec::with_capacity(width * height * 4);
        for y in 0..height {
            for x in 0..width {
                pixels.extend_from_slice(if x > width / 2 && y > height / 2 {
                    &patch
                } else {
                    &base
                });
            }
        }
        write_png(path, width, height, &pixels);
    }

    fn write_png(path: &Path, width: usize, height: usize, pixels: &[u8]) {
        let file = File::create(path).unwrap();
        let mut encoder = png::Encoder::new(file, width as u32, height as u32);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(pixels).unwrap();
    }

    #[test]
    fn contrast_matches_wcag() {
        let black = Colour::new(0.0, 0.0, 0.0);
        let white = Colour::new(1.0, 1.0, 1.0);
        assert!((contrast(black, white) - 21.0).abs() <= 0.01);
        assert!((contrast(white, white) - 1.0).abs() <= 0.0001);
        let mid = Colour::new(0.5, 0.25, 0.75);
        assert!((contrast(black, mid) - contrast(mid, black)).abs() <= 0.0001);
    }

    #[test]
    fn extract_finds_the_accent() {
        let dir = TempDir::new();
        let path = dir.path().join("test.png");
        write_mixed(&path, 200, 200, [40, 40, 45, 255], [32, 160, 150, 255]);
        let palette = extract(&path).unwrap();
        assert!(palette.check().is_empty(), "generated palette failed: {:?}", palette.check());
        assert!(
            palette.accent.g > palette.accent.r && palette.accent.b > palette.accent.r,
            "accent {} is not the teal patch",
            palette.accent.hex()
        );
    }

    #[test]
    fn extract_is_dark_for_a_dark_image() {
        let dir = TempDir::new();
        let path = dir.path().join("dark.png");
        write_mixed(&path, 120, 120, [18, 18, 22, 255], [220, 120, 60, 255]);
        let palette = extract(&path).unwrap();
        assert!(palette.luminance < 0.35, "reported luminance {}", palette.luminance);
        assert!(relative_luminance(palette.background) <= 0.2, "background {} is not dark", palette.background.hex());
    }

    #[test]
    fn extract_is_light_for_a_light_image() {
        let dir = TempDir::new();
        let path = dir.path().join("light.png");
        write_mixed(&path, 120, 120, [240, 238, 245, 255], [40, 110, 200, 255]);
        let palette = extract(&path).unwrap();
        assert!(palette.luminance >= 0.35, "reported luminance {}", palette.luminance);
        assert!(relative_luminance(palette.background) >= 0.6, "background {} is not light", palette.background.hex());
        assert!(palette.check().is_empty(), "light palette failed: {:?}", palette.check());
    }

    #[test]
    fn every_shipped_wallpaper_produces_a_readable_palette() {
        let wallpapers = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../public/wallpapers");
        let mut paths: Vec<_> = match fs::read_dir(wallpapers) {
            Ok(entries) => entries.filter_map(Result::ok).map(|entry| entry.path()).collect(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => panic!("read wallpaper directory: {error}"),
        };
        paths.sort();
        if paths.is_empty() {
            eprintln!("no wallpapers in the checkout");
            return;
        }
        for path in paths {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            match extract(&path) {
                Err(error) => panic!("{name}: {error}"),
                Ok(palette) => {
                    let problems = palette.check();
                    assert!(problems.is_empty(), "{name} produces an unreadable palette: {problems:?}");
                }
            }
        }
    }

    #[test]
    fn image_with_no_mid_tone_still_produces_a_palette() {
        for (name, colour) in [
            ("black", [0, 0, 0, 255]),
            ("white", [255, 255, 255, 255]),
        ] {
            let dir = TempDir::new();
            let path = dir.path().join(format!("{name}.png"));
            write_image(&path, 80, 80, colour);
            let palette = extract(&path).unwrap_or_else(|error| panic!("{name} image: {error}"));
            assert!(palette.check().is_empty(), "{name} image unreadable: {:?}", palette.check());
        }
    }

    #[test]
    fn small_image_is_read_in_full() {
        let dir = TempDir::new();
        let path = dir.path().join("small.png");
        write_image(&path, 8, 8, [30, 160, 140, 255]);
        let palette = extract(&path).unwrap();
        let want = relative_luminance(Colour::new(30.0 / 255.0, 160.0 / 255.0, 140.0 / 255.0));
        assert!((palette.luminance - want).abs() <= 0.06, "luminance {} suggests subsampling", palette.luminance);
    }

    #[test]
    fn write_and_load_round_trip() {
        let roles = BTreeMap::from([
            ("surface".to_owned(), Colour::new(0.1, 0.1, 0.11)),
            ("primary".to_owned(), Colour::new(0.9, 0.68, 0.19)),
        ]);
        let dir = TempDir::new();
        let path = dir.path().join("nested/colors.json");
        write(&path, &roles).unwrap();
        let loaded = load(&path).unwrap();
        for (name, want) in roles {
            assert_eq!(loaded[&name].hex(), want.hex(), "{name}");
        }
    }

    #[test]
    fn load_reports_broken_file() {
        let dir = TempDir::new();
        let path = dir.path().join("colors.json");
        fs::write(&path, b"{ not json").unwrap();
        assert!(load(path).is_err(), "truncated palette loaded as valid");
    }

    #[test]
    fn hex_is_always_six_digits() {
        for colour in [
            Colour::new(0.0, 0.0, 0.0),
            Colour::new(1.0, 1.0, 1.0),
            Colour::new(0.5, 0.0, 0.0),
            Colour::new(0.0, 1.0, 0.0),
            Colour::new(0.0, 0.0, 1.0),
        ] {
            let hex = colour.hex();
            assert_eq!(hex.len(), 7, "{hex}");
            assert!(hex.starts_with('#'), "{hex}");
            assert_eq!(hex.to_lowercase(), hex, "{hex}");
        }
    }

    #[test]
    fn clamp_keeps_colours_in_range() {
        assert_eq!(clamp01(-0.5), 0.0);
        assert_eq!(clamp01(1.5), 1.0);
        assert_eq!(clamp01(0.25), 0.25);
    }

    #[test]
    fn colour_json_reads_hex_and_legacy_objects() {
        let hex: Colour = serde_json::from_str("\"#aabbcc\"").unwrap();
        assert_eq!(hex.hex(), "#aabbcc");
        let legacy: Colour = serde_json::from_str(r#"{"R":0.1,"G":0.2,"B":0.3}"#).unwrap();
        assert_eq!(legacy, Colour::new(0.1, 0.2, 0.3));
        assert_eq!(serde_json::to_string(&hex).unwrap(), "\"#aabbcc\"");
    }

    #[test]
    fn dim_text_is_less_prominent_than_text() {
        for colour in [
            [18, 18, 22, 255],
            [240, 238, 245, 255],
            [90, 40, 40, 255],
            [20, 90, 70, 255],
        ] {
            let dir = TempDir::new();
            let path = dir.path().join("seed.png");
            write_image(&path, 64, 64, colour);
            let palette = extract(&path).unwrap();
            let text_contrast = contrast(palette.text, palette.background);
            let dim_contrast = contrast(palette.text_dim, palette.background);
            assert!(
                dim_contrast < text_contrast,
                "background {}: dim {} ({dim_contrast:.2}:1) >= text {} ({text_contrast:.2}:1)",
                palette.background.hex(), palette.text_dim.hex(), palette.text.hex()
            );
            assert!(dim_contrast >= MINIMUM_CONTRAST, "dim text {} is {dim_contrast:.2}:1", palette.text_dim.hex());
        }
    }

    #[test]
    fn border_is_visible_but_not_text() {
        let dir = TempDir::new();
        let path = dir.path().join("seed.png");
        write_image(&path, 64, 64, [30, 30, 36, 255]);
        let palette = extract(&path).unwrap();
        let border = contrast(palette.border, palette.background);
        assert!(border >= 1.15, "border {} is {border:.2}:1 and invisible", palette.border.hex());
        assert!(border < contrast(palette.text, palette.background), "border {} is as strong as text", palette.border.hex());
    }
}
