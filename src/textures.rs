//! Loads material images (PNG/JPEG) once and keeps them cached by path + modification time.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::SystemTime;

pub type Image = Arc<image::RgbaImage>;

const MAX_SIZE: u32 = 1024;

fn cache() -> &'static Mutex<HashMap<String, (Option<SystemTime>, Result<Image, String>)>> {
    static C: OnceLock<Mutex<HashMap<String, (Option<SystemTime>, Result<Image, String>)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Load (or reuse) an image. Large images are scaled down to 1024 px for display and previews.
pub fn load(path: &str) -> Result<Image, String> {
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if let Some((t, r)) = cache().lock().unwrap().get(path) {
        if *t == mtime {
            return r.clone();
        }
    }
    let r = (|| {
        if !Path::new(path).is_file() {
            return Err(format!("image not found: {path}"));
        }
        let img = image::open(path).map_err(|e| format!("cannot read image {path}: {e}"))?;
        let img = if img.width() > MAX_SIZE || img.height() > MAX_SIZE {
            img.resize(MAX_SIZE, MAX_SIZE, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        Ok(Arc::new(img.to_rgba8()))
    })();
    cache().lock().unwrap().insert(path.to_string(), (mtime, r.clone()));
    r
}

/// Is this a readable PNG/JPEG? Returns the file's own size (exports embed or copy the file as
/// it is; only the viewport's and the billboard renderer's copy is scaled down to 1024 px).
pub fn check(path: &str) -> Result<(u32, u32), String> {
    let lower = path.to_ascii_lowercase();
    if !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
        return Err(format!("textures must be .png, .jpg or .jpeg files: {path}"));
    }
    load(path)?;
    image::image_dimensions(path).map_err(|e| format!("cannot read image {path}: {e}"))
}

/// The size of the copy the viewport and the billboard renderer use (at most 1024 px).
pub fn preview_size(path: &str) -> Option<(u32, u32)> {
    load(path).ok().map(|i| (i.width(), i.height()))
}

/// Nearest-neighbour sample with repeat wrapping; uv origin is the image's top-left.
pub fn sample(img: &image::RgbaImage, u: f32, v: f32) -> [u8; 4] {
    let (w, h) = (img.width() as f32, img.height() as f32);
    let x = ((u.rem_euclid(1.0)) * w) as u32 % img.width();
    let y = ((v.rem_euclid(1.0)) * h) as u32 % img.height();
    img.get_pixel(x, y).0
}

// ---------------------------------------------------------------------------------------------
// Bark pictures that don't repeat cleanly
//
// Bark is drawn with its picture repeated around and along the stem. A picture whose top edge
// doesn't continue into its bottom edge (or left into right) shows a straight line wherever it
// repeats, which looks like a seam between two textures. Such pictures are made to repeat: near
// the edge that doesn't match, the picture fades into a copy of itself shifted by half its size,
// whose middle continues smoothly across that edge. Pictures that already repeat are left as
// they are, and so are pictures with transparency (leaves).

/// Width of the band along a non-matching edge in which the shifted copy takes over, as a share
/// of the picture's size on that axis.
const EDGE_BAND: f32 = 0.22;

fn px_diff(a: &image::Rgba<u8>, b: &image::Rgba<u8>) -> f32 {
    (0..3).map(|c| (a.0[c] as f32 - b.0[c] as f32).abs()).sum::<f32>()
}

/// Which repeat edges of a picture don't meet: (left/right, top/bottom). An edge is out of
/// step when the jump across it is clearly larger than the step between neighbouring rows
/// (columns) inside the picture. Pictures with transparency report none.
pub fn edge_seams(img: &image::RgbaImage) -> (bool, bool) {
    let (w, h) = img.dimensions();
    if w < 8 || h < 8 || img.pixels().any(|p| p.0[3] < 250) {
        return (false, false);
    }
    let sx = (w / 256).max(1);
    let sy = (h / 256).max(1);
    // mean jump between two rows / two columns
    let row = |y0: u32, y1: u32| (0..w).step_by(sx as usize).map(|x| px_diff(img.get_pixel(x, y0), img.get_pixel(x, y1))).sum::<f32>() / w.div_ceil(sx) as f32;
    let col = |x0: u32, x1: u32| (0..h).step_by(sy as usize).map(|y| px_diff(img.get_pixel(x0, y), img.get_pixel(x1, y))).sum::<f32>() / h.div_ceil(sy) as f32;
    let inner = |n: u32, f: &dyn Fn(u32, u32) -> f32| (0..32).map(|i| n / 8 + i * (n * 3 / 4) / 32).map(|i| f(i, i + 1)).sum::<f32>() / 32.0;
    let out_of_step = |edge: f32, inside: f32| edge > 1.6 * inside + 6.0;
    (out_of_step(col(w - 1, 0), inner(w, &col)), out_of_step(row(h - 1, 0), inner(h, &row)))
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The weight of the half-shifted copy at texel `i` of `n`: 1 on the edge, fading to 0 within
/// [`EDGE_BAND`] of it (so the copy's own break, in the middle, never shows).
fn shifted_weight(i: u32, n: u32) -> f32 {
    let c = (i as f32 + 0.5) / n as f32;
    let d = c.min(1.0 - c);
    1.0 - smooth(d / EDGE_BAND)
}

/// The picture made to repeat across the given edges (see [`edge_seams`]). Colour pictures keep
/// their contrast where the two copies overlap (the mix is rescaled around the picture's mean
/// instead of averaging the detail away); normal maps are mixed as directions.
pub fn make_seamless(img: &image::RgbaImage, seams: (bool, bool), normal: bool) -> image::RgbaImage {
    let (w, h) = img.dimensions();
    let n = (w as f64 * h as f64).max(1.0);
    let mean: [f32; 4] = std::array::from_fn(|c| (img.pixels().map(|p| p.0[c] as f64).sum::<f64>() / n) as f32);
    let mix = |a: &image::Rgba<u8>, b: &image::Rgba<u8>, wb: f32| -> image::Rgba<u8> {
        let wa = 1.0 - wb;
        if normal {
            let v = |p: &image::Rgba<u8>| glam::Vec3::new(p.0[0] as f32, p.0[1] as f32, p.0[2] as f32) / 127.5 - glam::Vec3::ONE;
            let d = (v(a) * wa + v(b) * wb).normalize_or(glam::Vec3::Z);
            let e = (d + glam::Vec3::ONE) * 127.5;
            image::Rgba([e.x.round().clamp(0.0, 255.0) as u8, e.y.round().clamp(0.0, 255.0) as u8, e.z.round().clamp(0.0, 255.0) as u8, (a.0[3] as f32 * wa + b.0[3] as f32 * wb).round() as u8])
        } else {
            let k = 1.0 / (wa * wa + wb * wb).sqrt();
            image::Rgba(std::array::from_fn(|c| {
                let x = mean[c] + ((a.0[c] as f32 - mean[c]) * wa + (b.0[c] as f32 - mean[c]) * wb) * k;
                x.round().clamp(0.0, 255.0) as u8
            }))
        }
    };
    let mut out = img.clone();
    if seams.1 {
        let src = out.clone();
        for y in 0..h {
            let wb = shifted_weight(y, h);
            if wb <= 0.0 {
                continue;
            }
            let ys = (y + h / 2) % h;
            for x in 0..w {
                out.put_pixel(x, y, mix(src.get_pixel(x, y), src.get_pixel(x, ys), wb));
            }
        }
    }
    if seams.0 {
        let src = out.clone();
        for x in 0..w {
            let wb = shifted_weight(x, w);
            if wb <= 0.0 {
                continue;
            }
            let xs = (x + w / 2) % w;
            for y in 0..h {
                out.put_pixel(x, y, mix(src.get_pixel(x, y), src.get_pixel(xs, y), wb));
            }
        }
    }
    out
}

fn seamless_cache() -> &'static Mutex<HashMap<String, (Option<SystemTime>, Result<Image, String>)>> {
    static C: OnceLock<Mutex<HashMap<String, (Option<SystemTime>, Result<Image, String>)>>> = OnceLock::new();
    C.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Which edges a material's pictures are blended across: decided on its colour picture (so its
/// normal map follows the same edges), or on the normal map when it has no colour picture.
pub fn material_seams(color: Option<&str>, normal_map: Option<&str>) -> (bool, bool) {
    static C: OnceLock<Mutex<HashMap<String, (Option<SystemTime>, (bool, bool))>>> = OnceLock::new();
    let Some(path) = color.or(normal_map) else { return (false, false) };
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    let cache = C.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some((t, s)) = cache.lock().unwrap().get(path) {
        if *t == mtime {
            return *s;
        }
    }
    let s = load(path).ok().map(|img| edge_seams(&img)).unwrap_or((false, false));
    cache.lock().unwrap().insert(path.to_string(), (mtime, s));
    s
}

/// Like [`load`], for a picture repeated along stems: blended across the edges that don't
/// meet (`seams`, from [`material_seams`]). The plain picture when it repeats already.
pub fn load_bark(path: &str, seams: (bool, bool), normal: bool) -> Result<Image, String> {
    let img = load(path)?;
    if !seams.0 && !seams.1 {
        return Ok(img);
    }
    let key = format!("{}{}{}:{path}", seams.0 as u8, seams.1 as u8, normal as u8);
    let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
    if let Some((t, r)) = seamless_cache().lock().unwrap().get(&key) {
        if *t == mtime {
            return r.clone();
        }
    }
    let r: Result<Image, String> = Ok(Arc::new(make_seamless(&img, seams, normal)));
    seamless_cache().lock().unwrap().insert(key, (mtime, r.clone()));
    r
}

/// The full-size picture for exports and bakes, blended across `seams`: None when nothing needs
/// blending (use the file as it is).
pub fn full_bark(path: &str, seams: (bool, bool), normal: bool) -> Result<Option<image::RgbaImage>, String> {
    if !seams.0 && !seams.1 {
        return Ok(None);
    }
    let img = image::open(path).map_err(|e| format!("cannot read image {path}: {e}"))?.to_rgba8();
    Ok(Some(make_seamless(&img, seams, normal)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture dark at the bottom and light at the top: its rows repeat with a jump.
    fn ramp(w: u32, h: u32) -> image::RgbaImage {
        image::RgbaImage::from_fn(w, h, |x, y| {
            let v = (40.0 + 180.0 * y as f32 / (h - 1) as f32 + ((x * 7 + y * 13) % 11) as f32) as u8;
            image::Rgba([v, v, v, 255])
        })
    }

    #[test]
    fn a_picture_that_does_not_repeat_is_blended_across_its_edge() {
        let img = ramp(64, 128);
        let seams = edge_seams(&img);
        assert_eq!(seams, (false, true));
        let out = make_seamless(&img, seams, false);
        let row = |im: &image::RgbaImage, y0: u32, y1: u32| (0..64).map(|x| px_diff(im.get_pixel(x, y0), im.get_pixel(x, y1))).sum::<f32>() / 64.0;
        // the jump across the repeat edge is now like any step inside the picture
        assert!(row(&out, 127, 0) < 1.6 * row(&out, 64, 65) + 6.0, "{} vs {}", row(&out, 127, 0), row(&out, 64, 65));
        assert_eq!(edge_seams(&out), (false, false));
        // the middle of the picture is untouched
        assert_eq!(out.get_pixel(10, 64), img.get_pixel(10, 64));
    }

    #[test]
    fn repeating_and_transparent_pictures_are_left_alone() {
        let tile = image::RgbaImage::from_fn(64, 64, |x, y| {
            let v = (128.0 + 60.0 * ((x as f32 / 64.0 * std::f32::consts::TAU).sin() + (y as f32 / 64.0 * std::f32::consts::TAU * 2.0).cos())) as u8;
            image::Rgba([v, v, v, 255])
        });
        assert_eq!(edge_seams(&tile), (false, false));
        let mut leaf = ramp(64, 128);
        leaf.get_pixel_mut(0, 0).0[3] = 0;
        assert_eq!(edge_seams(&leaf), (false, false));
    }
}
