//! Material Studio documents as Arbor materials (2026-12-10; the design is the game's
//! `docs/arbor-ms-interop.md`).
//!
//! A material slot can be linked to a Material Studio document (`.msgraph`,
//! [`crate::model::MaterialStudioLink`]). Arbor bakes the document's maps itself, with Material
//! Studio's own crates: `ms_graph` reads the document and `ms_engine` evaluates it on the GPU and
//! hands back its finished maps through `collect_maps`, the one function Material Studio's preview
//! and every one of its exports read. So a material looks in Arbor as it does in Material Studio,
//! by construction.
//!
//! THE BAKE writes every connected channel as `<stem>_<channel>.png` (Material Studio's channel
//! ids: albedo, normal, roughness, metallic, ao, height, emission, subsurface; opacity rides in
//! the albedo's alpha, as Material Studio merges it) into a folder of the platform's cache, one
//! per (document, resolution), with a `manifest.json` naming them, the document's modification
//! time and size when baked, and whether it has opacity. The manifest is the only state: the app,
//! the headless MCP server and a second process all read the same files.
//!
//! THE DERIVED FIELDS: [`apply`] points a linked material's `texture` at the baked albedo, its
//! `normal_map` at the baked normal map (Material Studio's are OpenGL style, so no green flip) and
//! its `alpha_cutout` at the document's opacity, so every reader of a material (the viewport, the
//! CPU renderer, the billboard, the blend bake, OBJ and GLB export) wears the document unchanged.
//!
//! THE WATCH: a bake is stale when the document's modification time or size differs from the
//! manifest's ([`is_current`]); the app polls that and re-bakes in the background ([`request`]),
//! and the MCP tools bake what is stale before they render or export ([`ensure`]).
//!
//! The engine (its own wgpu device, never the viewport's) is made on the first bake, so a project
//! without a linked material never opens one.

use crate::model::{Document, MaterialStudioLink};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Bake resolutions offered in the material panel (any power of two 16..8192 is accepted).
pub const RESOLUTIONS: [u32; 6] = [256, 512, 1024, 2048, 4096, 8192];

/// A bake's record, `manifest.json` beside its maps.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug, Default)]
#[serde(default)]
pub struct Baked {
    pub document: String,
    /// The document's modification time (ns since the epoch) and size when it was baked.
    pub document_mtime_ns: u128,
    pub document_len: u64,
    /// The size the maps were baked at.
    pub resolution: u32,
    /// Channel id -> file name in the bake's folder.
    pub maps: BTreeMap<String, String>,
    /// The document has an opacity channel (in the albedo's alpha).
    pub opacity: bool,
    /// The document's own name (Material Studio's `Graph::name`).
    pub name: String,
    /// Ambient occlusion, roughness and metallic packed into R, G and B, as glTF's occlusion and
    /// metallicRoughness textures read them (`<stem>_orm.png`): written when the document has
    /// any of the three (a missing one: occlusion 1, roughness 1, metallic 0). Arbor's packing,
    /// not a Material Studio channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orm: Option<String>,
}

impl Baked {
    pub fn path(&self, link: &MaterialStudioLink, channel: &str) -> Option<PathBuf> {
        self.maps.get(channel).map(|f| bake_dir(link).join(f))
    }
    pub fn orm_path(&self, link: &MaterialStudioLink) -> Option<PathBuf> {
        self.orm.as_ref().map(|f| bake_dir(link).join(f))
    }
}

/// Where bakes are kept: `ARBOR_MS_CACHE`, else the platform's cache folder.
fn cache_root() -> PathBuf {
    if let Some(p) = std::env::var_os("ARBOR_MS_CACHE") {
        return PathBuf::from(p);
    }
    app_cache().join("material-studio")
}

/// The application's cache folder (Material Studio bakes, `crate::organ`'s textures).
pub(crate) fn app_cache() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let base = if cfg!(target_os = "macos") {
        home.join("Library/Caches/Arbor Studio")
    } else if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("Arbor Studio/cache")
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".cache")).join("arbor-studio")
    };
    base
}

/// FNV-1a: a folder name that stays the same across Rust versions (std's hasher may not).
pub(crate) fn fnv(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// The bake's folder for a link: one per (document, resolution).
pub fn bake_dir(link: &MaterialStudioLink) -> PathBuf {
    let stem = Path::new(&link.document).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "material".into());
    let stem: String = stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    let res = link.resolution.map(|r| r.to_string()).unwrap_or_else(|| "doc".into());
    cache_root().join(format!("{stem}-{res}-{:016x}", fnv(&link.document)))
}

/// The document's identity on disk: modification time (ns) and size.
fn stamp(document: &str) -> Option<(u128, u64)> {
    let m = std::fs::metadata(document).ok()?;
    let t = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_nanos();
    Some((t, m.len()))
}

/// The bake on disk for a link, if any (read once per manifest version).
pub fn manifest(link: &MaterialStudioLink) -> Option<Baked> {
    type Cache = HashMap<PathBuf, (Option<SystemTime>, Option<Baked>)>;
    static C: OnceLock<Mutex<Cache>> = OnceLock::new();
    let path = bake_dir(link).join("manifest.json");
    let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let cache = C.get_or_init(Default::default);
    if let Some((t, b)) = cache.lock().unwrap().get(&path) {
        if *t == mtime {
            return b.clone();
        }
    }
    let b = std::fs::read_to_string(&path).ok().and_then(|s| serde_json::from_str::<Baked>(&s).ok());
    cache.lock().unwrap().insert(path, (mtime, b.clone()));
    b
}

/// Whether the bake on disk is of the document as it is now (and all its files are there).
pub fn is_current(link: &MaterialStudioLink) -> bool {
    let (Some(b), Some((t, len))) = (manifest(link), stamp(&link.document)) else { return false };
    b.document_mtime_ns == t && b.document_len == len && b.maps.keys().all(|c| b.path(link, c).is_some_and(|p| p.is_file()))
}

/// Points every linked material's derived fields at its bake (see the module's notes). Returns
/// whether anything changed. Materials whose document has never been baked keep their fields.
pub fn apply(doc: &mut Document) -> bool {
    let mut changed = false;
    for m in &mut doc.materials {
        let Some(link) = m.material_studio.clone() else { continue };
        let Some(b) = manifest(&link) else { continue };
        let tex = b.path(&link, "albedo").map(|p| p.display().to_string());
        let nrm = b.path(&link, "normal").map(|p| p.display().to_string());
        if m.texture != tex || m.normal_map != nrm || m.alpha_cutout != b.opacity || (nrm.is_some() && m.normal_flip_green) {
            m.texture = tex;
            m.normal_map = nrm;
            m.alpha_cutout = b.opacity;
            // Material Studio's normal maps are OpenGL style (its normal_from_height.wgsl).
            m.normal_flip_green = false;
            changed = true;
        }
    }
    changed
}

/// The links of a document's materials, each once.
pub fn links(doc: &Document) -> Vec<MaterialStudioLink> {
    let mut out: Vec<MaterialStudioLink> = vec![];
    for l in doc.materials.iter().filter_map(|m| m.material_studio.clone()) {
        if !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

/// Bakes every stale link of a document now (blocking) and applies the bakes. Returns the errors,
/// one line per document that failed.
pub fn ensure(doc: &mut Document) -> Vec<String> {
    let mut errors = vec![];
    for l in links(doc) {
        if !is_current(&l) {
            if let Err(e) = bake(&l) {
                errors.push(format!("{}: {e}", l.document));
            }
        }
    }
    apply(doc);
    errors
}

// ---- background bakes -------------------------------------------------------------------------

#[derive(Default)]
struct Jobs {
    running: HashSet<MaterialStudioLink>,
    /// Finished since the last `take_finished`: the link and its result.
    finished: Vec<(MaterialStudioLink, Result<Baked, String>)>,
    /// The last error per link (cleared by a good bake).
    errors: HashMap<MaterialStudioLink, String>,
}

fn jobs() -> &'static Mutex<Jobs> {
    static J: OnceLock<Mutex<Jobs>> = OnceLock::new();
    J.get_or_init(Default::default)
}

/// Bakes a link in the background unless it is current or already baking. `wake` runs when it
/// is done (the app's repaint).
pub fn request(link: &MaterialStudioLink, wake: impl FnOnce() + Send + 'static) {
    if is_current(link) {
        return;
    }
    {
        let mut j = jobs().lock().unwrap();
        // A failed bake is not retried until the document changes again (no bake loop on a
        // broken document): its error is kept with the document's stamp.
        if j.running.contains(link) || j.errors.get(link).is_some_and(|e| e.starts_with(&stamp_tag(link))) {
            return;
        }
        j.running.insert(link.clone());
    }
    let link = link.clone();
    std::thread::spawn(move || {
        let r = bake(&link);
        let mut j = jobs().lock().unwrap();
        j.running.remove(&link);
        match &r {
            Ok(_) => {
                j.errors.remove(&link);
            }
            Err(e) => {
                j.errors.insert(link.clone(), format!("{}{e}", stamp_tag(&link)));
            }
        }
        j.finished.push((link, r));
        drop(j);
        wake();
    });
}

/// The document's stamp as an error prefix, so an error is tied to the version that failed.
fn stamp_tag(link: &MaterialStudioLink) -> String {
    let (t, n) = stamp(&link.document).unwrap_or((0, 0));
    format!("\u{1}{t}:{n}\u{1}")
}

/// Bakes finished since the last call.
pub fn take_finished() -> Vec<(MaterialStudioLink, Result<Baked, String>)> {
    std::mem::take(&mut jobs().lock().unwrap().finished)
}

/// Whether a link is baking now.
pub fn is_baking(link: &MaterialStudioLink) -> bool {
    jobs().lock().unwrap().running.contains(link)
}

/// The last bake's error for a link, if it failed.
pub fn last_error(link: &MaterialStudioLink) -> Option<String> {
    jobs().lock().unwrap().errors.get(link).map(|e| e.rsplit('\u{1}').next().unwrap_or(e).to_string())
}

// ---- the bake itself --------------------------------------------------------------------------

/// Bakes a link now (blocking; bakes are serialised on the one engine) and writes its manifest.
#[cfg(feature = "material-studio")]
pub fn bake(link: &MaterialStudioLink) -> Result<Baked, String> {
    use ms_engine::Engine;
    static ENGINE: OnceLock<Mutex<Option<Engine>>> = OnceLock::new();
    /// Above this the engine's texture cache is dropped (it keeps every node's result by hash).
    const CACHE_LIMIT: u64 = 1 << 30;

    let path = Path::new(&link.document);
    let (t, len) = stamp(&link.document).ok_or_else(|| format!("cannot read {}", link.document))?;
    let text = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", link.document))?;
    let mut graph = ms_graph::Graph::from_json(&text).map_err(|e| format!("not a Material Studio document: {e}"))?;
    // Image inputs' relative paths are read from the document's folder (Material Studio's rule).
    graph.base_dir = path.parent().map(Path::to_path_buf);
    if let Some(r) = link.resolution {
        graph.resolution = r;
    }
    let mut guard = ENGINE.get_or_init(|| Mutex::new(None)).lock().unwrap_or_else(|p| p.into_inner());
    if guard.as_ref().is_some_and(|e| e.cache_bytes() > CACHE_LIMIT) {
        *guard = None;
    }
    if guard.is_none() {
        *guard = Some(Engine::new().map_err(|e| e.to_string())?);
    }
    let engine = guard.as_mut().expect("made above");
    engine.evaluate(&graph).map_err(|e| e.to_string())?;
    let (maps, opacity) = ms_engine::collect_maps(engine, &graph).map_err(|e| e.to_string())?;
    drop(guard);
    if maps.is_empty() {
        return Err("the document has no connected material output".into());
    }

    let dir = bake_dir(link);
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    let stem = dir.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let stem = Path::new(&link.document).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(stem);
    let mut out = Baked { document: link.document.clone(), document_mtime_ns: t, document_len: len, resolution: graph.resolution, opacity, name: graph.name.clone(), ..Default::default() };
    for m in &maps {
        let id = m.channel.id();
        let file = format!("{stem}_{id}.png");
        let keep_alpha = id == "albedo" && opacity;
        let img = image::RgbaImage::from_raw(m.image.width, m.image.height, m.image.rgba.clone()).ok_or("a map's size does not match its pixels")?;
        let dynimg = image::DynamicImage::ImageRgba8(img);
        let dynimg = if keep_alpha {
            dynimg
        } else if m.channel.is_color() {
            image::DynamicImage::ImageRgb8(dynimg.to_rgb8())
        } else {
            image::DynamicImage::ImageLuma8(dynimg.to_luma8())
        };
        write_atomic(&dir.join(&file), &dynimg)?;
        out.maps.insert(id.to_string(), file);
    }
    // glTF's packing of the three data maps (see `Baked::orm`)
    let of = |id: &str| maps.iter().find(|m| m.channel.id() == id).map(|m| &m.image);
    let (ao, rough, metal) = (of("ao"), of("roughness"), of("metallic"));
    if let Some(first) = ao.or(rough).or(metal) {
        let (w, h) = (first.width, first.height);
        let px = |m: Option<&ms_engine::Image8>, i: usize, none: u8| m.filter(|m| (m.width, m.height) == (w, h)).map(|m| m.rgba[i * 4]).unwrap_or(none);
        let orm = image::RgbImage::from_fn(w, h, |x, y| {
            let i = (y * w + x) as usize;
            image::Rgb([px(ao, i, 255), px(rough, i, 255), px(metal, i, 0)])
        });
        let file = format!("{stem}_orm.png");
        write_atomic(&dir.join(&file), &image::DynamicImage::ImageRgb8(orm))?;
        out.orm = Some(file);
    }
    // Files of channels the document no longer has: removed, so no reader takes a stale map.
    if let Some(old) = manifest(link) {
        for (c, f) in old.maps {
            if !out.maps.contains_key(&c) {
                let _ = std::fs::remove_file(dir.join(f));
            }
        }
    }
    let json = serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?;
    let tmp = dir.join("manifest.json.tmp");
    std::fs::write(&tmp, json).and_then(|_| std::fs::rename(&tmp, dir.join("manifest.json"))).map_err(|e| format!("cannot write the manifest: {e}"))?;
    Ok(out)
}

#[cfg(not(feature = "material-studio"))]
pub fn bake(_link: &MaterialStudioLink) -> Result<Baked, String> {
    Err("this build of Arbor Studio has no Material Studio support (built without the `material-studio` feature)".into())
}

/// Writes a PNG beside its final name and renames it into place, so a reader (the viewport's
/// texture cache, an export) never sees half a file.
#[cfg_attr(not(feature = "material-studio"), allow(dead_code))]
fn write_atomic(path: &Path, img: &image::DynamicImage) -> Result<(), String> {
    let tmp = path.with_extension("png.tmp");
    img.save_with_format(&tmp, image::ImageFormat::Png).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

#[cfg(all(test, feature = "material-studio"))]
mod tests {
    use super::*;
    use crate::model::Material;

    /// A document of Material Studio's own, its albedo a uniform colour and its opacity a checker.
    fn document(dir: &Path, rgb: [f32; 3]) -> PathBuf {
        let g = serde_json::json!({
            "version": 1, "name": "test leaf", "resolution": 64, "next_id": 5,
            "nodes": [
                {"id": 1, "kind": "uniform_color", "pos": [0, 0], "params": {"color": [rgb[0], rgb[1], rgb[2], 1.0]}},
                {"id": 2, "kind": "output", "pos": [200, 0], "params": {"channel": 0}},
                {"id": 3, "kind": "checker", "pos": [0, 200], "params": {}},
                {"id": 4, "kind": "output", "pos": [200, 200], "params": {"channel": 7}}
            ],
            "edges": [
                {"from": 1, "to": 2, "to_port": "input"},
                {"from": 3, "to": 4, "to_port": "input"}
            ]
        });
        let p = dir.join("leaf.msgraph");
        std::fs::write(&p, serde_json::to_string_pretty(&g).unwrap()).unwrap();
        p
    }

    #[test]
    fn a_linked_material_wears_its_bake_and_follows_the_document() {
        let tmp = std::env::temp_dir().join(format!("arbor-msbake-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        std::env::set_var("ARBOR_MS_CACHE", tmp.join("cache"));
        let doc_path = document(&tmp, [0.8, 0.2, 0.1]);
        let link = MaterialStudioLink { document: doc_path.display().to_string(), resolution: Some(32) };
        let mut doc = crate::model::Document::default();
        let id = doc.add_material(Material { material_studio: Some(link.clone()), ..Default::default() });
        assert!(!is_current(&link));

        let errors = ensure(&mut doc);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(is_current(&link));
        let m = doc.material(id).unwrap();
        let tex = m.texture.clone().expect("the albedo is the material's texture");
        assert!(m.alpha_cutout, "the opacity channel makes it a cut-out");
        let img = image::open(&tex).unwrap().to_rgba8();
        assert_eq!(img.dimensions(), (32, 32), "baked at the link's resolution");
        let alphas: HashSet<u8> = img.pixels().map(|p| p.0[3]).collect();
        assert!(alphas.contains(&0) && alphas.contains(&255), "opacity in the albedo's alpha: {alphas:?}");
        let red = img.pixels().find(|p| p.0[3] == 255).unwrap().0;
        assert!(red[0] > 150 && red[1] < 80, "{red:?}");

        // The document is saved again with another colour: stale, then baked anew.
        std::thread::sleep(std::time::Duration::from_millis(20));
        document(&tmp, [0.1, 0.3, 0.9]);
        assert!(!is_current(&link));
        assert!(ensure(&mut doc).is_empty());
        let img = image::open(doc.material(id).unwrap().texture.as_ref().unwrap()).unwrap().to_rgba8();
        let blue = img.pixels().find(|p| p.0[3] == 255).unwrap().0;
        assert!(blue[2] > 150 && blue[0] < 80, "{blue:?}");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
