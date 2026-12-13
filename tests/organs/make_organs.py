# Run: Blender -b --factory-startup -P tests/organs/make_organs.py -- tests/organs
# Three small organ GLBs for Arbor Studio's tests (LANG-14). +Y points away from the stem.
import bpy, bmesh, math, sys
out = sys.argv[sys.argv.index("--")+1]

def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)

def image(name, w, h, fn, alpha=False):
    img = bpy.data.images.new(name, w, h, alpha=alpha)
    px = []
    for y in range(h):
        for x in range(w):
            px.extend(fn(x/(w-1), y/(h-1)))
    img.pixels = px
    img.pack()
    return img

def material(name, img, cutout=False, double=False, rough=0.6):
    m = bpy.data.materials.new(name)
    m.use_nodes = True
    nt = m.node_tree
    bsdf = nt.nodes["Principled BSDF"]
    tex = nt.nodes.new("ShaderNodeTexImage"); tex.image = img
    nt.links.new(tex.outputs["Color"], bsdf.inputs["Base Color"])
    if cutout:
        nt.links.new(tex.outputs["Alpha"], bsdf.inputs["Alpha"])
        m.blend_method = 'CLIP' if hasattr(m, "blend_method") else None
        try: m.surface_render_method = 'DITHERED'
        except Exception: pass
    bsdf.inputs["Roughness"].default_value = rough
    m.use_backface_culling = not double
    return m

def export(obj, path, cutout=False):
    for o in bpy.data.objects: o.select_set(o == obj)
    bpy.context.view_layer.objects.active = obj
    bpy.ops.export_scene.gltf(filepath=path, use_selection=True, export_format='GLB', export_yup=True)

def mesh_obj(name, bm):
    me = bpy.data.meshes.new(name); bm.to_mesh(me); bm.free()
    o = bpy.data.objects.new(name, me); bpy.context.scene.collection.objects.link(o)
    return o

# bud: a closed, pointed ellipsoid of green sepals, Blender +Z (glTF +Y) away from the stem
reset()
bm = bmesh.new()
bmesh.ops.create_uvsphere(bm, u_segments=10, v_segments=8, radius=0.5, calc_uvs=True)
for v in bm.verts:
    t = v.co.z + 0.5
    v.co.x *= 0.55 * (1.0 - 0.6*max(0, t-0.5)); v.co.y *= 0.55 * (1.0 - 0.6*max(0, t-0.5)); v.co.z = t
o = mesh_obj("bud", bm)
for f in o.data.polygons: f.use_smooth = True
o.data.materials.append(material("bud_green", image("bud_tex", 16, 16, lambda u, v: (0.25+0.2*v, 0.45+0.2*v, 0.15, 1.0))))
export(o, f"{out}/bud.glb")

# blossom: five petals on a disc facing +Y (Blender +Z), a cutout texture, double-sided
reset()
bm = bmesh.new()
uv = bm.loops.layers.uv.new()
for k in range(5):
    a = k * 2*math.pi/5
    c, s = math.cos(a), math.sin(a)
    pts = [(-0.12, 0.0), (0.12, 0.0), (0.18, 0.45), (-0.18, 0.45)]
    vs = [bm.verts.new((px*-s + py*c, px*c + py*s, 0.12*py)) for px, py in pts]
    f = bm.faces.new(vs)
    for l, (pu, pv) in zip(f.loops, [(0,0),(1,0),(1,1),(0,1)]): l[uv].uv = (pu, pv)
o = mesh_obj("blossom", bm)
def petal(u, v):
    inside = (abs(u-0.5)*2) < (0.6 + 0.4*v) * (1.0 - max(0, v-0.85)*5)
    return (0.95, 0.55+0.2*v, 0.75, 1.0 if inside else 0.0)
o.data.materials.append(material("petal_pink", image("petal_tex", 32, 32, petal, alpha=True), cutout=True, double=True))
export(o, f"{out}/blossom.glb")

# fruit: a round berry hanging (its stalk end at the bottom, glTF -Y: +Y points away from the stem)
reset()
bm = bmesh.new()
bmesh.ops.create_uvsphere(bm, u_segments=12, v_segments=8, radius=0.5, calc_uvs=True)
for v in bm.verts: v.co.z += 0.5
o = mesh_obj("berry", bm)
for f in o.data.polygons: f.use_smooth = True
o.data.materials.append(material("berry_red", image("berry_tex", 16, 16, lambda u, v: (0.55+0.2*v, 0.08, 0.12, 1.0)), rough=0.3))
export(o, f"{out}/fruit.glb")
