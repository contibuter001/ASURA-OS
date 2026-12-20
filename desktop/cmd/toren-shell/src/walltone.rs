//! Wallpaper CIE L* tone/detail grid, ported from Go walltone.go.

use crate::support::{matugen_cache_home, run_command_output, write_json_file};
use crate::theming::{is_file, is_video, live_frame};
use serde_json::{Map, Value};
use std::path::PathBuf;

/// Grid dimensions and sub-cells-per-axis inside one cell.
pub const WALL_TONE_COLS: usize = 8;
pub const WALL_TONE_ROWS: usize = 8;
pub const WALL_TONE_SUB: usize = 4;

/// The map every wallpaper-floating surface watches.
pub fn wallpaper_tone_path() -> PathBuf {
    matugen_cache_home()
        .join("toren")
        .join("wallpaper-tone.json")
}

/// Sample `pic` into the on-disk map. A video is measured through the same
/// still the palette uses. On failure the previous map stands.
pub fn write_wallpaper_tone(pic: &str) {
    if pic.is_empty() || !is_file(pic) {
        return;
    }
    let still;
    let image = if is_video(pic) {
        still = live_frame(pic);
        if still.is_empty() {
            return;
        }
        still.as_str()
    } else {
        pic
    };
    let Some(map) = wall_tone_map(image) else {
        return;
    };
    let _ = write_json_file(&wallpaper_tone_path(), &map);
}

/// Build the published map for `img`: 8x8 mean-L* grid, per-cell population
/// standard deviation grid, and frame mean, all in L* units.
pub fn wall_tone_map(img: &str) -> Option<Map<String, Value>> {
    let (grid, detail) = wall_tone_maps(img)?;
    let sum: f64 = grid.iter().sum();
    let lstar = round2(sum / grid.len() as f64);
    let grid_values: Vec<Value> = grid.into_iter().map(Value::from).collect();
    let detail_values: Vec<Value> = detail.into_iter().map(Value::from).collect();
    let mut out = Map::new();
    out.insert("cols".into(), Value::from(WALL_TONE_COLS as u64));
    out.insert("rows".into(), Value::from(WALL_TONE_ROWS as u64));
    out.insert("lstar".into(), Value::from(lstar));
    out.insert("grid".into(), Value::Array(grid_values));
    out.insert("detail".into(), Value::Array(detail_values));
    Some(out)
}

/// Decode `img` once, area-averaged, to an 8*4 square and reduce each cell.
pub fn wall_tone_maps(img: &str) -> Option<(Vec<f64>, Vec<f64>)> {
    let sc = WALL_TONE_COLS * WALL_TONE_SUB;
    let sr = WALL_TONE_ROWS * WALL_TONE_SUB;
    let vf = format!("scale={sc}:{sr}:flags=area");
    let out = run_command_output(
        "ffmpeg",
        &[
            "-v",
            "error",
            "-i",
            img,
            "-vf",
            &vf,
            "-frames:v",
            "1",
            "-pix_fmt",
            "rgb24",
            "-f",
            "rawvideo",
            "-",
        ],
    )
    .ok()?;
    if out.len() < sc * sr * 3 {
        return None;
    }
    let mut sub_l = Vec::with_capacity(sc * sr);
    for i in 0..sc * sr {
        sub_l.push(lstar_from_y(rel_luminance(
            out[i * 3],
            out[i * 3 + 1],
            out[i * 3 + 2],
        )));
    }
    Some(wall_tone_reduce(&sub_l))
}

/// Reduce a row-major buffer of sub-cell L* values to per-cell mean and
/// population standard deviation grids.
pub fn wall_tone_reduce(sub_l: &[f64]) -> (Vec<f64>, Vec<f64>) {
    let sc = WALL_TONE_COLS * WALL_TONE_SUB;
    let n = WALL_TONE_COLS * WALL_TONE_ROWS;
    let mut grid = vec![0.0; n];
    let mut detail = vec![0.0; n];
    let mut sub = [0.0f64; WALL_TONE_SUB * WALL_TONE_SUB];
    for cy in 0..WALL_TONE_ROWS {
        for cx in 0..WALL_TONE_COLS {
            let mut i = 0;
            for sy in 0..WALL_TONE_SUB {
                for sx in 0..WALL_TONE_SUB {
                    sub[i] = sub_l[(cy * WALL_TONE_SUB + sy) * sc + cx * WALL_TONE_SUB + sx];
                    i += 1;
                }
            }
            let (mean, sd) = cell_stats(&sub);
            let cell = cy * WALL_TONE_COLS + cx;
            grid[cell] = round2(mean);
            detail[cell] = round2(sd);
        }
    }
    (grid, detail)
}

/// Mean and population standard deviation of a cell's sub-cell samples.
pub fn cell_stats(vs: &[f64]) -> (f64, f64) {
    if vs.is_empty() {
        return (0.0, 0.0);
    }
    let sum: f64 = vs.iter().sum();
    let mean = sum / vs.len() as f64;
    let ss: f64 = vs
        .iter()
        .map(|v| {
            let d = v - mean;
            d * d
        })
        .sum();
    (mean, (ss / vs.len() as f64).sqrt())
}

/// WCAG relative luminance: sRGB channels linearised, then CIE Y weights.
pub fn rel_luminance(r8: u8, g8: u8, b8: u8) -> f64 {
    fn lin(v: u8) -> f64 {
        let u = f64::from(v) / 255.0;
        if u <= 0.04045 {
            u / 12.92
        } else {
            ((u + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * lin(r8) + 0.7152 * lin(g8) + 0.0722 * lin(b8)
}

/// Map relative luminance to CIE L* (0..100).
pub fn lstar_from_y(y: f64) -> f64 {
    if y <= 216.0 / 24389.0 {
        y * 24389.0 / 27.0
    } else {
        y.cbrt() * 116.0 - 16.0
    }
}

/// Round to two decimal places (half away from zero, like Go math.Round).
pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::support::parse_matugen_tones as parse_tones;
    use crate::testutil::temp_dir;

    #[test]
    fn wall_tone_lstar() {
        let cases = [
            ("black", 0u8, 0u8, 0u8, 0.0f64),
            ("white", 255, 255, 255, 100.0),
            ("mid gray", 128, 128, 128, 53.6),
        ];
        for (name, r, g, b, want) in cases {
            let got = lstar_from_y(rel_luminance(r, g, b));
            assert!(
                (got - want).abs() <= 0.5,
                "{name}: L* = {got:.2}, want {want:.1}"
            );
        }
    }

    #[test]
    fn parse_matugen_tones_forwarded() {
        let out = br##"{"colors":{},"palettes":{
            "primary":{"0":{"color":"#000000"},"40":{"color":"#96406d"},"80":{"color":"#ffafd3"}},
            "neutral_variant":{"50":{"color":"#7a7580"}},
            "empty":{}
        }}"##;
        let ramps = parse_tones(out).expect("palette-bearing document parses");
        assert_eq!(ramps["primary"]["40"], "#96406d");
        assert_eq!(ramps["neutralVariant"]["50"], "#7a7580");
        assert!(!ramps.contains_key("empty"));
        assert!(parse_tones(br#"{"colors":{}}"#).is_none());
    }

    #[test]
    fn cell_stats_cases() {
        let cases: [(&str, &[f64], f64, f64); 3] = [
            ("flat", &[50.0, 50.0, 50.0, 50.0], 50.0, 0.0),
            (
                "black/white split",
                &[0.0, 0.0, 100.0, 100.0],
                50.0,
                50.0,
            ),
            ("empty", &[], 0.0, 0.0),
        ];
        for (name, vs, want_mean, want_sd) in cases {
            let (mean, sd) = cell_stats(vs);
            assert!(
                (mean - want_mean).abs() <= 1e-9 && (sd - want_sd).abs() <= 1e-9,
                "{name}: mean={mean:.4} sd={sd:.4}, want mean={want_mean:.4} sd={want_sd:.4}"
            );
        }
    }

    #[test]
    fn wall_tone_reduce_flat_and_edge() {
        let sc = WALL_TONE_COLS * WALL_TONE_SUB;
        let sr = WALL_TONE_ROWS * WALL_TONE_SUB;

        let flat = vec![42.0; sc * sr];
        let (grid, detail) = wall_tone_reduce(&flat);
        assert_eq!(grid.len(), 64);
        assert_eq!(detail.len(), 64);
        for i in 0..grid.len() {
            assert_eq!(grid[i], 42.0, "flat cell {i} grid");
            assert_eq!(detail[i], 0.0, "flat cell {i} detail");
        }

        let split = 14;
        let mut edge = vec![0.0; sc * sr];
        for y in 0..sr {
            for x in 0..sc {
                if x >= split {
                    edge[y * sc + x] = 100.0;
                }
            }
        }
        let (_grid, detail) = wall_tone_reduce(&edge);
        for cy in 0..WALL_TONE_ROWS {
            for cx in 0..WALL_TONE_COLS {
                let cell = cy * WALL_TONE_COLS + cx;
                if cx == 3 {
                    assert!(
                        detail[cell] >= 40.0,
                        "straddle cell ({cx},{cy}) detail={}",
                        detail[cell]
                    );
                } else {
                    assert_eq!(
                        detail[cell], 0.0,
                        "uniform cell ({cx},{cy}) detail={}",
                        detail[cell]
                    );
                }
            }
        }
    }

    #[test]
    fn wall_tone_map_missing_image() {
        let missing = temp_dir().join("does-not-exist.png");
        assert!(wall_tone_map(missing.to_str().unwrap()).is_none());
    }
}
