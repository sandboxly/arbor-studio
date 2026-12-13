//! Buds, blossoms and fruit: a mesh supplied as a GLB, placed along a stem like a leaf
//! (Langsommar LANG-14, 2026-12-13: "we need to add support for fruit, bud and blossom meshes
//! which can be supplied as GLB files").
//!
//! THE CONVENTION. The model's +Y points AWAY from the stem it grows on. For a bud or blossom
//! that is the way it faces, with its stalk end at the bottom. For a fruit it is the way it
//! hangs, so model a hanging berry with its stalk at the BOTTOM, or flip it on export. The model
//! is normalised as a leaf model is (`crate::leafmesh::finish`), except that its size is its
//! LARGEST extent, so a flat blossom's "size" is its width. The lowest point, centred, sits on
//! the stem.
//!
//! THE MATERIAL comes with the file: base colour factor and texture, normal map, alpha mask
//! (cutout) and double-sidedness, from the material of the primitive with the most triangles.
//! The GLB's images are written out beside Arbor Studio's other caches (`msbake::app_cache`)
//! and become a document material ([`adopt`]), so the viewport, the billboard and every
//! export wear it through the existing material paths. A model with several materials draws
//! whole in that one. Bake its parts into one texture set first.

use crate::leafmesh::LeafMesh;
use crate::model::{Document, Material};
use glam::{Mat4, Vec3};
use std::path::{Path, PathBuf};

/// A GLB organ: its geometry in the leaf convention and the material it brought.
#[derive(Clone, Debug)]
pub struct Organ {
    pub mesh: LeafMesh,
    pub material: Material,
}

/// Read a GLB: every mesh primitive, transformed by its node, as one mesh, plus its material.
pub fn load(path: &str) -> Result<Organ, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let (gltf, buffers, images) = gltf::import_slice(repair(bytes)).map_err(|e| format!("{path}: {e}"))?;
    let mut out = LeafMesh { pos: Vec::new(), nrm: Vec::new(), uv: Vec::new(), tris: Vec::new() };
    let mut has_normals = true;
    // (triangles, material index) per primitive: the one with the most names the material
    let mut best: Option<(usize, Option<usize>)> = None;
    let scene = gltf.default_scene().or_else(|| gltf.scenes().next()).ok_or_else(|| format!("{path} has no scene"))?;
    let mut stack: Vec<(gltf::Node, Mat4)> = scene.nodes().map(|n| (n, Mat4::IDENTITY)).collect();
    while let Some((node, parent)) = stack.pop() {
        let world = parent * Mat4::from_cols_array_2d(&node.transform().matrix());
        let nmat = world.inverse().transpose();
        for c in node.children() {
            stack.push((c, world));
        }
        let Some(mesh) = node.mesh() else { continue };
        for prim in mesh.primitives() {
            if prim.mode() != gltf::mesh::Mode::Triangles {
                continue;
            }
            let r = prim.reader(|b| buffers.get(b.index()).map(|d| &d.0[..]));
            let Some(ps) = r.read_positions() else { continue };
            let base = out.pos.len() as u32;
            let ps: Vec<Vec3> = ps.map(|p| world.transform_point3(Vec3::from(p))).collect();
            let n = ps.len();
            out.pos.extend(ps);
            match r.read_normals() {
                Some(ns) => out.nrm.extend(ns.map(|q| nmat.transform_vector3(Vec3::from(q)).normalize_or(Vec3::Y))),
                None => {
                    has_normals = false;
                    out.nrm.extend(std::iter::repeat_n(Vec3::ZERO, n));
                }
            }
            match r.read_tex_coords(0) {
                // glTF's v runs down the image; the leaf models' (OBJ's) up
                Some(t) => out.uv.extend(t.into_f32().map(|[u, v]| [u, 1.0 - v])),
                None => out.uv.extend(std::iter::repeat_n([0.5, 0.5], n)),
            }
            let idx: Vec<u32> = match r.read_indices() {
                Some(i) => i.into_u32().collect(),
                None => (0..n as u32).collect(),
            };
            // a mirrored node turns its triangles inside out: keep them facing out
            let flip = world.determinant() < 0.0;
            let before = out.tris.len();
            for t in idx.chunks_exact(3) {
                let t = if flip { [t[0], t[2], t[1]] } else { [t[0], t[1], t[2]] };
                out.tris.push(t.map(|i| base + i));
            }
            let tris = out.tris.len() - before;
            if best.is_none_or(|b| tris > b.0) {
                best = Some((tris, prim.material().index()));
            }
        }
    }
    let mesh = crate::leafmesh::finish(out, has_normals, path, true)?;
    let mat = best.and_then(|b| b.1).and_then(|i| gltf.materials().nth(i));
    let material = match mat {
        Some(m) => material(path, &m, &images)?,
        None => Material { name: stem(path), color: [255, 255, 255], ..Default::default() },
    };
    Ok(Organ { mesh, material })
}

/// Blender 5.2's exporter writes `"texCoord":-1` for an image node with no UV input wired, which
/// the glTF schema (an unsigned index) and the gltf crate refuse. It means the first UV set: the
/// GLB's JSON chunk is rewritten so, padded again to four bytes, before parsing.
fn repair(bytes: Vec<u8>) -> Vec<u8> {
    const BAD: &str = "\"texCoord\":-1";
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" || &bytes[16..20] != b"JSON" {
        return bytes;
    }
    let jl = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let Some(json) = bytes.get(20..20 + jl).and_then(|j| std::str::from_utf8(j).ok()) else { return bytes };
    if !json.contains(BAD) {
        return bytes;
    }
    let mut fixed = json.replace(BAD, "\"texCoord\":0").into_bytes();
    while fixed.len() % 4 != 0 {
        fixed.push(b' ');
    }
    let rest = &bytes[20 + jl..];
    let total = 12 + 8 + fixed.len() + rest.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(&bytes[0..8]);
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(fixed.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&fixed);
    out.extend_from_slice(rest);
    out
}

fn stem(path: &str) -> String {
    Path::new(path).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "organ".into())
}

/// The GLB material as a document material, its images written to the cache.
fn material(path: &str, m: &gltf::Material, images: &[gltf::image::Data]) -> Result<Material, String> {
    let pbr = m.pbr_metallic_roughness();
    let f = pbr.base_color_factor();
    let c = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
    let dir = cache_dir(path);
    let save = |tex: Option<gltf::texture::Texture>, name: &str| -> Result<Option<String>, String> {
        let Some(t) = tex else { return Ok(None) };
        let Some(img) = images.get(t.source().index()) else { return Ok(None) };
        let file = dir.join(format!("{name}.png"));
        write_png(img, &file)?;
        Ok(Some(file.display().to_string()))
    };
    let texture = save(pbr.base_color_texture().map(|t| t.texture()), "albedo")?;
    let normal = m.normal_texture();
    let normal_strength = normal.as_ref().map(|n| n.scale()).unwrap_or(1.0);
    let normal_map = save(normal.map(|n| n.texture()), "normal")?;
    let mut out = Material {
        name: m.name().map(str::to_string).unwrap_or_else(|| stem(path)),
        // the factor is linear; a material's colour is sRGB
        color: [c(f[0]), c(f[1]), c(f[2])],
        texture,
        normal_map,
        normal_strength,
        roughness: pbr.roughness_factor(),
        alpha_cutout: m.alpha_mode() == gltf::material::AlphaMode::Mask || (m.alpha_mode() == gltf::material::AlphaMode::Blend),
        double_sided: m.double_sided(),
        ..Default::default()
    };
    out.clamp();
    Ok(out)
}

/// One folder per GLB file (by path), for the images it carries.
fn cache_dir(path: &str) -> PathBuf {
    let s: String = stem(path).chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    crate::msbake::app_cache().join("organs").join(format!("{s}-{:016x}", crate::msbake::fnv(path)))
}

fn write_png(img: &gltf::image::Data, file: &Path) -> Result<(), String> {
    use gltf::image::Format;
    let (w, h) = (img.width, img.height);
    let rgba: Vec<u8> = match img.format {
        Format::R8G8B8A8 => img.pixels.clone(),
        Format::R8G8B8 => img.pixels.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        Format::R8 => img.pixels.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        Format::R8G8 => img.pixels.chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        f => return Err(format!("{}: images in {f:?} are not supported", file.display())),
    };
    let buf = image::RgbaImage::from_raw(w, h, rgba).ok_or("bad image size")?;
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    buf.save(file).map_err(|e| format!("{}: {e}", file.display()))
}

/// Give an organ generator its model's material: a document material made from the GLB (or the
/// one made earlier from the same file, refreshed), unless the generator already wears another
/// material the user chose. Returns an error to show when the file cannot be read.
pub fn adopt(doc: &mut Document, gen_id: u32) -> Result<(), String> {
    let Some(g) = doc.get(gen_id) else { return Ok(()) };
    if !g.kind.is_organ() {
        return Ok(());
    }
    let Some(path) = g.params.leaf_mesh.clone().filter(|p| p.to_ascii_lowercase().ends_with(".glb")) else { return Ok(()) };
    let organ = load(&path)?;
    let tag = organ_tag(&path);
    // the material made from this file before, if any: kept (with its id) and refreshed
    let made = doc.materials.iter().find(|m| m.name.ends_with(&tag)).map(|m| m.id);
    let mine = match g.material {
        None => true,
        Some(id) => Some(id) == made || doc.material(id).is_none(),
    };
    if !mine {
        return Ok(());
    }
    let mut m = organ.material;
    m.name = format!("{}{tag}", m.name);
    let id = match made {
        Some(id) => {
            if let Some(slot) = doc.material_mut(id) {
                m.id = id;
                *slot = m;
            }
            id
        }
        None => doc.add_material(m),
    };
    if let Some(g) = doc.get_mut(gen_id) {
        g.material = Some(id);
    }
    Ok(())
}

/// The suffix that marks a material as made from a GLB: its file name.
fn organ_tag(path: &str) -> String {
    format!(" ({})", Path::new(path).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{GenKind, LeafShape};

    fn fixture(name: &str) -> String {
        format!("{}/tests/organs/{name}.glb", env!("CARGO_MANIFEST_DIR"))
    }

    #[test]
    fn glbs_load_normalised_with_their_material() {
        for name in ["bud", "blossom", "fruit"] {
            let o = load(&fixture(name)).unwrap();
            let m = &o.mesh;
            assert!(!m.tris.is_empty(), "{name}: no triangles");
            assert_eq!(m.pos.len(), m.nrm.len());
            assert_eq!(m.pos.len(), m.uv.len());
            let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
            for p in &m.pos {
                lo = lo.min(*p);
                hi = hi.max(*p);
            }
            // the largest extent is 1, the lowest point is on the stem, centred
            assert!(((hi - lo).max_element() - 1.0).abs() < 1e-4, "{name}: extent {:?}", hi - lo);
            assert!(lo.y.abs() < 1e-5, "{name}: base at {}", lo.y);
            assert!(((lo.x + hi.x) * 0.5).abs() < 1e-4 && ((lo.z + hi.z) * 0.5).abs() < 1e-4, "{name}: not centred");
            // the material and its texture come out of the file
            let t = o.material.texture.as_deref().unwrap_or_else(|| panic!("{name}: no texture"));
            assert!(Path::new(t).exists(), "{name}: {t} not written");
            assert!(crate::textures::check(t).is_ok(), "{name}: {t} unreadable");
        }
        // the blossom is the one that cuts out and shows both faces
        let b = load(&fixture("blossom")).unwrap().material;
        assert!(b.alpha_cutout && b.double_sided, "blossom: {b:?}");
        let f = load(&fixture("fruit")).unwrap().material;
        assert!(!f.alpha_cutout && !f.double_sided, "fruit: {f:?}");
        // the bud stands up: +Y (away from the stem) is its long axis
        let bud = load(&fixture("bud")).unwrap().mesh;
        let hi = bud.pos.iter().fold(Vec3::splat(f32::MIN), |a, p| a.max(*p));
        assert!(hi.y > hi.x * 1.5 && hi.y > hi.z * 1.5, "bud lies down: {hi:?}");
    }

    /// A trunk with branches, and buds, blossoms and fruit on the branches.
    fn organ_tree() -> (Document, [u32; 3], u32) {
        let mut doc = Document::default();
        let branches = doc.generators.iter().find(|g| g.kind == GenKind::Branches).map(|g| g.id).unwrap();
        let mut ids = [0; 3];
        for (k, (kind, name)) in [(GenKind::Buds, "bud"), (GenKind::Blossoms, "blossom"), (GenKind::Fruit, "fruit")].into_iter().enumerate() {
            let id = doc.add(kind, Some(branches), None).unwrap();
            doc.get_mut(id).unwrap().params.leaf_mesh = Some(fixture(name));
            adopt(&mut doc, id).unwrap();
            ids[k] = id;
        }
        doc.clamp_all();
        (doc, ids, branches)
    }

    #[test]
    fn organs_grow_at_the_tips_and_along_the_stems() {
        let (doc, [bud, blossom, fruit], branches) = organ_tree();
        let sk = crate::grow::grow(&doc, 0);
        let tips: Vec<Vec3> = sk.stems.iter().filter(|s| s.gen == branches).map(|s| *s.points.last().unwrap()).collect();
        assert!(!tips.is_empty());
        for id in [bud, blossom] {
            let on: Vec<_> = sk.leaves.iter().filter(|l| l.gen == id).collect();
            // one at every branch tip (some may be pruned by the density draw: none are here)
            assert_eq!(on.len(), tips.len(), "gen {id}");
            for l in on {
                assert_eq!(l.shape, LeafShape::Mesh);
                let d = tips.iter().map(|t| t.distance(l.pos)).fold(f32::MAX, f32::min);
                assert!(d < 1e-4, "gen {id}: {d} m from the nearest tip");
            }
        }
        let fr: Vec<_> = sk.leaves.iter().filter(|l| l.gen == fruit).collect();
        assert!(fr.len() > tips.len(), "fruit: {} on {} stems", fr.len(), tips.len());
        // fruit hangs
        assert!(fr.iter().all(|l| l.dir.y < -0.3), "fruit does not hang");
    }

    #[test]
    fn organs_wear_their_glbs_material_once() {
        let (mut doc, ids, _) = organ_tree();
        let n = doc.materials.len();
        for id in ids {
            let mid = doc.get(id).unwrap().material.expect("no material adopted");
            let m = doc.material(mid).unwrap();
            assert!(m.texture.is_some(), "{}: no texture", m.name);
            // adopting again (a reload, an MCP update) refreshes that material, adds none
            adopt(&mut doc, id).unwrap();
            assert_eq!(doc.get(id).unwrap().material, Some(mid));
        }
        assert_eq!(doc.materials.len(), n);
        // a material the user chose stays
        let other = doc.add_material(Material::default());
        doc.get_mut(ids[0]).unwrap().material = Some(other);
        adopt(&mut doc, ids[0]).unwrap();
        assert_eq!(doc.get(ids[0]).unwrap().material, Some(other));
        // the organ's geometry is in the mesh, in its own material
        let sk = crate::grow::grow(&doc, 0);
        let mesh = crate::grow::build_mesh(&doc, &sk, 0);
        let fruit_mat = doc.get(ids[2]).unwrap().material.unwrap();
        assert!(mesh.vmat.iter().filter(|&&m| m == fruit_mat).count() > 100);
        // and it is exported: the GLB names the fruit's material and carries its texture
        let path = std::env::temp_dir().join(format!("arbor_organ_test_{}.glb", std::process::id()));
        crate::export::export(&doc, &path, crate::export::Format::Glb, false, false, false).unwrap();
        // (read as JSON: the export's custom _CROWN_DEPTH needs the gltf crate's extras feature)
        let b = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let jl = u32::from_le_bytes(b[12..16].try_into().unwrap()) as usize;
        let j: serde_json::Value = serde_json::from_slice(&b[20..20 + jl]).unwrap();
        let name = &crate::export::safe_name(&doc.material(fruit_mat).unwrap().name);
        let mats = j["materials"].as_array().unwrap();
        let m = mats.iter().find(|m| m["name"].as_str() == Some(name.as_str())).unwrap_or_else(|| panic!("{name} not exported"));
        assert!(m["pbrMetallicRoughness"]["baseColorTexture"].is_object(), "{name} has no texture");
        let blossom = crate::export::safe_name(&doc.material(doc.get(ids[1]).unwrap().material.unwrap()).unwrap().name);
        let bm = mats.iter().find(|m| m["name"].as_str() == Some(blossom.as_str())).unwrap();
        assert_eq!(bm["alphaMode"].as_str(), Some("MASK"), "{blossom}");
        assert_eq!(bm["doubleSided"].as_bool(), Some(true), "{blossom}");
    }

    #[test]
    fn organs_cannot_have_children() {
        let (mut doc, ids, _) = organ_tree();
        assert!(doc.add(GenKind::Branches, Some(ids[1]), None).is_err());
    }
}
