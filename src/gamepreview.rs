//! The viewport's GAME view (2026-12-10; the design is Langsommar's `docs/arbor-ms-interop.md`,
//! step B): the tree drawn by Langsommar's own renderer, the game's `ls_render` crate (its
//! `modelpreview`: the game's sky, sun at a chosen hour, cascaded shadows, GTAO, TAA and grade),
//! in this process on a wgpu device of its own, the frames read back into an egui texture. Behind
//! the cargo feature `langsommar` (a path dependency on the game's checkout beside this one).
//!
//! This module is the adapter and nothing else: it turns the shown mesh into one part per material
//! (as the GLB writer groups them; texture coordinates in glTF's convention), says what each part
//! wears (a Material Studio material's bake, or the material's own pictures; its colour as the
//! part's colour factor), follows the viewport's camera, and runs the renderer on a thread of its
//! own (its device and textures stay there). Pictures are decoded on that thread too.
//!
//! What the game view does not show until the game's tree shading moves into `ls_render` (step
//! C): the per-vertex colour (branch shading, leaf variation), leaves' backlight and subsurface,
//! and wind. The viewport says so.

use crate::grow::Mesh;
use crate::model::Document;
use ls_render::glb;
use ls_render::matpreview::MapImage;
use ls_render::modelpreview::{ModelPreview, PartLook};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// The ground the tree stands on: a disc of meadow green (sRGB), this many tree radii across.
const GROUND_RGB: [u8; 3] = [92, 104, 58];
const GROUND_RADII: f32 = 4.0;

/// One picture a part wears, as the worker loads it.
#[derive(Clone, Debug, PartialEq)]
struct MapFile {
    channel: &'static str,
    path: String,
    /// A DirectX-style normal map: its green is flipped (the game's props read OpenGL style).
    flip_green: bool,
    /// The bark's edges that don't repeat, blended as the viewport blends them (`Document::bark_seams`).
    seams: (bool, bool),
}

type MapFiles = Vec<MapFile>;

enum Cmd {
    Model(Vec<glb::Part>),
    Part(usize, MapFiles, PartLook),
    View([f32; 3], f32, f32, f32),
    Hour(f32),
    Size(u32, u32),
    Ground(Option<(f32, [u8; 3])>),
}

/// A finished frame: width, height, RGBA8.
type Frame = (u32, u32, Vec<u8>);

#[derive(Default)]
struct Out {
    frame: Option<Frame>,
    /// The renderer and its GPU, or what went wrong.
    status: String,
    error: Option<String>,
}

/// The game view's state on the UI thread.
pub struct GamePreview {
    tx: Sender<Cmd>,
    out: Arc<Mutex<Out>>,
    texture: Option<egui::TextureHandle>,
    /// What was last sent, so only changes are.
    mesh_version: Option<u64>,
    /// The material of each part sent, and what it was last sent wearing.
    slots: Vec<Slot>,
    looks: Vec<String>,
    view: Option<([f32; 3], f32, f32, f32)>,
    hour: Option<f32>,
    size: Option<(u32, u32)>,
    ground: Option<f32>,
}

/// The folder a package puts the renderer's runtime data in (the milky way, the stars, the clouds,
/// the moon: `data/` of github.com/sandboxly/langsommar-render's `game/`), beside the program on
/// Windows and Linux and in the app's `Resources/` on macOS.
const BUNDLED: &str = "langsommar";

/// Points the renderer at the data the package carries, before any thread reads it. ls_render looks
/// for Langsommar's `game/` folder and panics without it, which a download does not have (LANG-76);
/// a build from the checkouts finds that folder itself, and an `LS_GAME_DIR` already set wins.
pub fn use_bundled_data() {
    if std::env::var_os("LS_GAME_DIR").is_some() {
        return;
    }
    let Some(bin) = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf)) else { return };
    for dir in [bin.join(BUNDLED), bin.join("../Resources").join(BUNDLED)] {
        if dir.join("data/stars.bin").is_file() {
            std::env::set_var("LS_GAME_DIR", &dir);
            return;
        }
    }
}

/// The text of a caught panic.
fn panic_text(e: &(dyn std::any::Any + Send)) -> String {
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "unknown error".into())
}

impl GamePreview {
    /// Starts the renderer's thread; `wake` asks the UI for a repaint when a frame is ready.
    pub fn new(wake: impl Fn() + Send + 'static) -> GamePreview {
        let (tx, rx) = channel();
        let out = Arc::new(Mutex::new(Out { status: "Starting Langsommar's renderer…".into(), ..Default::default() }));
        let o = out.clone();
        std::thread::Builder::new().name("game view".into()).spawn(move || run(rx, o, wake)).expect("a thread");
        GamePreview { tx, out, texture: None, mesh_version: None, slots: vec![], looks: vec![], view: None, hour: None, size: None, ground: None }
    }

    /// Brings the renderer up to date with the viewport: the mesh (when `mesh_version` moved),
    /// what each part wears, the camera, the hour and the frame's size in pixels.
    #[allow(clippy::too_many_arguments)]
    pub fn sync(&mut self, doc: &Document, mesh: &Mesh, mesh_version: u64, show_leaves: bool, cam: &crate::render::Camera, hour: f32, size: (u32, u32)) {
        let leaves_key = mesh_version.wrapping_mul(2) + show_leaves as u64;
        if self.mesh_version != Some(leaves_key) {
            let (parts, slots) = parts_of(doc, mesh, show_leaves);
            self.looks.clear();
            let _ = self.tx.send(Cmd::Model(parts));
            self.mesh_version = Some(leaves_key);
            self.slots = slots;
            let radius = (mesh.radius * GROUND_RADII).max(12.0);
            if self.ground != Some(radius) {
                let _ = self.tx.send(Cmd::Ground(Some((radius, GROUND_RGB))));
                self.ground = Some(radius);
            }
        }
        for (i, slot) in self.slots.iter().enumerate() {
            let (files, look) = wears(doc, *slot);
            let key = format!("{files:?}{look:?}{:?}", files.iter().map(|f| file_version(&f.path)).collect::<Vec<_>>());
            if self.looks.get(i) != Some(&key) {
                let _ = self.tx.send(Cmd::Part(i, files, look));
                if self.looks.len() <= i {
                    self.looks.resize(i + 1, String::new());
                }
                self.looks[i] = key;
            }
        }
        let eye = cam.eye();
        // Arbor's camera looks from `eye` at its target; the game's yaw turns about +Y from
        // looking down -Z, and its pitch is up-positive: the same angles, the pitch negated.
        let v = ([eye.x, eye.y, eye.z], cam.yaw.to_radians(), -cam.pitch.to_radians(), cam.fov.to_radians());
        if self.view != Some(v) {
            let _ = self.tx.send(Cmd::View(v.0, v.1, v.2, v.3));
            self.view = Some(v);
        }
        if self.hour != Some(hour) {
            let _ = self.tx.send(Cmd::Hour(hour));
            self.hour = Some(hour);
        }
        if self.size != Some(size) {
            let _ = self.tx.send(Cmd::Size(size.0, size.1));
            self.size = Some(size);
        }
    }

    /// The latest frame as an egui texture (uploaded when a new one arrived).
    pub fn texture(&mut self, ctx: &egui::Context) -> Option<egui::TextureId> {
        if let Some((w, h, px)) = self.out.lock().unwrap().frame.take() {
            let img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &px);
            match &mut self.texture {
                Some(t) => t.set(img, egui::TextureOptions::LINEAR),
                None => self.texture = Some(ctx.load_texture("game-view", img, egui::TextureOptions::LINEAR)),
            }
        }
        self.texture.as_ref().map(|t| t.id())
    }

    /// The status line: the renderer and GPU, or the error.
    pub fn status(&self) -> (String, bool) {
        let o = self.out.lock().unwrap();
        match &o.error {
            Some(e) => (e.clone(), true),
            None => (o.status.clone(), false),
        }
    }
}

/// Which material a part wears.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Slot {
    DefaultBark,
    DefaultLeaves,
    Material(u32),
}

/// A file's version (its modification time), so a picture rewritten on disk (a Material Studio
/// document baked again) is sent again.
fn file_version(path: &str) -> u128 {
    std::fs::metadata(path).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0)
}

fn srgb_to_linear(c: u8) -> f32 {
    crate::export::srgb_to_linear(c as f32 / 255.0)
}

/// What a slot wears: its pictures and look.
fn wears(doc: &Document, slot: Slot) -> (MapFiles, PartLook) {
    let tint = |c: [u8; 3]| c.map(srgb_to_linear);
    match slot {
        Slot::DefaultBark => (vec![], PartLook { tint: tint(doc.settings.bark_color), ..Default::default() }),
        Slot::DefaultLeaves => (vec![], PartLook { tint: tint(doc.settings.leaf_color), ..Default::default() }),
        Slot::Material(id) => {
            let Some(m) = doc.material(id) else { return (vec![], PartLook::default()) };
            let mut files: MapFiles = vec![];
            let seams = doc.bark_seams(id);
            // A Material Studio material wears every map of its bake (msbake.rs) ...
            if let Some((link, b)) = m.material_studio.as_ref().and_then(|l| crate::msbake::manifest(l).map(|b| (l, b))) {
                for channel in ["albedo", "normal", "roughness", "metallic", "ao", "subsurface"] {
                    if let Some(p) = b.path(link, channel) {
                        files.push(MapFile { channel, path: p.display().to_string(), flip_green: false, seams });
                    }
                }
            } else {
                // ... any other its own pictures.
                if let Some(t) = &m.texture {
                    files.push(MapFile { channel: "albedo", path: t.clone(), flip_green: false, seams });
                }
                if let Some(n) = &m.normal_map {
                    files.push(MapFile { channel: "normal", path: n.clone(), flip_green: m.normal_flip_green, seams });
                }
            }
            (files, PartLook { cutout: m.alpha_cutout && m.texture.is_some(), uv: [1.0, 1.0], tint: tint(m.color) })
        }
    }
}

/// The mesh as one part per material slot: each triangle to its material (the first of a
/// gradient's two), its vertices copied once per part, texture coordinates scaled by a gradient
/// layer's own tiling and turned to glTF's (v down), colours linear.
fn parts_of(doc: &Document, m: &Mesh, show_leaves: bool) -> (Vec<glb::Part>, Vec<Slot>) {
    let mut slots: Vec<Slot> = vec![];
    let mut parts: Vec<glb::Part> = vec![];
    let mut remap: Vec<std::collections::HashMap<u32, u32>> = vec![];
    for (ti, tri) in m.tris.iter().enumerate() {
        let leaf = ti >= m.leaf_tri_start;
        if leaf && !show_leaves {
            continue;
        }
        let (_, mat, _) = m.tri_layers(doc, ti);
        let slot = match mat {
            crate::billboard::BILLBOARD_MAT => continue,
            0 if leaf => Slot::DefaultLeaves,
            0 => Slot::DefaultBark,
            id if id >= crate::blendbake::BAKED_BASE => Slot::DefaultBark,
            id => Slot::Material(id),
        };
        let si = match slots.iter().position(|s| *s == slot) {
            Some(i) => i,
            None => {
                slots.push(slot);
                parts.push(glb::Part { name: format!("{slot:?}"), material: 0, positions: vec![], normals: vec![], uvs: vec![], colors: vec![], indices: vec![] });
                remap.push(Default::default());
                slots.len() - 1
            }
        };
        let p = &mut parts[si];
        for &v in tri {
            let next = p.positions.len() as u32;
            let at = *remap[si].entry(v).or_insert(next);
            if at == next {
                let vi = v as usize;
                let sc = match slot {
                    Slot::Material(id) if !leaf => doc.layer_uv_scale(m.gen[vi], id),
                    _ => [1.0, 1.0],
                };
                let n = m.nrm[vi].normalize_or(glam::Vec3::Y);
                p.positions.push(m.pos[vi].into());
                p.normals.push(n.into());
                let uv = m.uv[vi];
                p.uvs.push([uv[0] * sc[0], 1.0 - uv[1] * sc[1]]);
                let c = crate::export::srgb_to_linear3(m.col[vi]);
                p.colors.push([c[0], c[1], c[2], 1.0]);
            }
            p.indices.push(at);
        }
    }
    (parts, slots)
}

/// The renderer's thread: owns the device, applies the commands, draws while the view settles.
fn run(rx: Receiver<Cmd>, out: Arc<Mutex<Out>>, wake: impl Fn()) {
    let made = std::panic::catch_unwind(|| ls_render::gpu::Gpu::new(None).0);
    let Ok(gpu) = made else {
        out.lock().unwrap().error = Some("Langsommar's renderer found no GPU adapter.".into());
        wake();
        return;
    };
    // A renderer that cannot start (its data missing) says so in the view instead of a dead thread.
    let mut p = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ModelPreview::new(gpu))) {
        Ok(p) => p,
        Err(e) => {
            out.lock().unwrap().error = Some(format!("Langsommar's renderer could not start: {}", panic_text(&*e)));
            wake();
            return;
        }
    };
    {
        let a = p.adapter();
        out.lock().unwrap().status = format!("Langsommar's renderer on {} ({:?})", a.name, a.backend);
    }
    loop {
        // Wait for work when settled; otherwise take what has come and draw.
        let first = if p.settling() {
            match rx.try_recv() {
                Ok(c) => Some(c),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(_) => return,
            }
        } else {
            match rx.recv() {
                Ok(c) => Some(c),
                Err(_) => return,
            }
        };
        for cmd in first.into_iter().chain(std::iter::from_fn(|| rx.try_recv().ok())) {
            let r = match cmd {
                Cmd::Model(parts) => {
                    p.set_model(parts);
                    Ok(())
                }
                Cmd::Part(i, files, look) => load_part(&mut p, i, &files, look),
                Cmd::View(eye, yaw, pitch, fov) => {
                    p.set_view(eye, yaw, pitch, fov);
                    Ok(())
                }
                Cmd::Hour(h) => {
                    p.set_hour(h);
                    Ok(())
                }
                Cmd::Size(w, h) => {
                    p.resize(w, h);
                    Ok(())
                }
                Cmd::Ground(g) => {
                    p.set_ground(g);
                    Ok(())
                }
            };
            if let Err(e) = r {
                out.lock().unwrap().error = Some(e);
            }
        }
        match p.frame() {
            Ok(Some(f)) => {
                let mut o = out.lock().unwrap();
                o.frame = Some(f);
                o.error = None;
                drop(o);
                wake();
            }
            Ok(None) => {}
            Err(e) => {
                out.lock().unwrap().error = Some(e);
                wake();
            }
        }
    }
}

/// Decodes a part's pictures (as the viewport sees them: bark blended across edges that don't
/// repeat, at most 1024 px) and hands them to the renderer.
fn load_part(p: &mut ModelPreview, part: usize, files: &[MapFile], look: PartLook) -> Result<(), String> {
    let mut images: Vec<(&'static str, image::RgbaImage)> = vec![];
    for f in files {
        let normal = f.channel == "normal";
        let img = if normal || f.channel == "albedo" { crate::textures::load_bark(&f.path, f.seams, normal) } else { crate::textures::load(&f.path) };
        let mut img = (*img.map_err(|e| format!("{}: {e}", f.channel))?).clone();
        if f.flip_green {
            for px in img.pixels_mut() {
                px.0[1] = 255 - px.0[1];
            }
        }
        images.push((f.channel, img));
    }
    let maps: Vec<MapImage> = images.iter().map(|(ch, img)| MapImage { channel: ch, width: img.width(), height: img.height(), rgba: img.as_raw() }).collect();
    if part < p.parts() {
        p.set_part(part, &maps, look)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The oak as parts: one a material slot, every triangle kept (bark and leaves), indices in
    /// range, texture coordinates turned to glTF's (v down), and no leaves when they are hidden.
    #[test]
    fn a_tree_becomes_one_part_per_material() {
        let doc = crate::model::preset("Oak").unwrap();
        let lm = crate::billboard::lod_mesh(&doc, 1);
        let m = &lm.mesh;
        let (parts, slots) = parts_of(&doc, m, true);
        assert_eq!(parts.len(), slots.len());
        assert!(slots.contains(&Slot::DefaultBark) || slots.iter().any(|s| matches!(s, Slot::Material(_))));
        let tris: usize = parts.iter().map(|p| p.indices.len() / 3).sum();
        assert_eq!(tris, m.tris.len());
        for p in &parts {
            assert!(p.indices.iter().all(|&i| (i as usize) < p.positions.len()));
            assert_eq!(p.positions.len(), p.uvs.len());
            assert_eq!(p.positions.len(), p.colors.len());
        }
        let first = m.tris[0][0] as usize;
        let uv0 = parts[0].uvs[parts[0].indices[0] as usize];
        assert!((uv0[1] - (1.0 - m.uv[first][1])).abs() < 1e-5 || slots[0] != Slot::DefaultBark, "v is turned down");
        let (bare, _) = parts_of(&doc, m, false);
        let bare_tris: usize = bare.iter().map(|p| p.indices.len() / 3).sum();
        assert_eq!(bare_tris, m.leaf_tri_start);
    }
}
