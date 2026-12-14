# ArborStudio

A procedural tree modeller with a built-in MCP server, so a coding agent can build, preview and export trees.

## Download

Ready-to-run builds are attached to each release on the GitHub **Releases** page: a disk image for macOS
(Apple silicon and Intel; drag ArborStudio to Applications), an installer for Windows (`.msi`) and a `.tar.gz`
for Linux. macOS may ask you to allow the app under System Settings > Privacy & Security the first time,
because the build is not notarised yet.

## Build from source

Install Rust (https://rustup.rs), then in this folder:

    cargo build --release                   # the program is target/release/arbor_studio

Linux also needs the usual window-system libraries, e.g. on Ubuntu:
`sudo apt install libgtk-3-dev libxkbcommon-dev libwayland-dev libgl1-mesa-dev`.

## Run

    cargo run --release                     # opens the window; MCP at http://127.0.0.1:7878/mcp
    arbor_studio --port 9000                # other MCP port (or env ARBOR_MCP_PORT)
    arbor_studio --mcp-stdio                # stdio MCP server; relays to the window and starts it if needed
    arbor_studio --headless --mcp-stdio     # stdio MCP server with no window at all (build scripts, CI)
    arbor_studio --headless                 # HTTP MCP server with no window
    arbor_studio --screenshot out.png       # save a picture of the window and exit
    arbor_studio --shot-script steps.json   # take the help's screenshots (see src/docshots.rs) and exit

## Website and help

The project website is https://sandboxly.github.io/arbor-studio/. `.github/workflows/docs.yml` builds it on
every push to `main` that changes `site/` or `docs/`: the landing page in `site/` becomes the root and the
user guide in `docs/` (plain HTML pages with screenshots) is published under `/docs/`. In the app, F1 or
**Help → ArborStudio Help** opens the guide in the default web browser (`src/help.rs`; set `ARBOR_HELP_URL`
to point the app at another copy, for example `file:///…/docs/`).

Both follow the Arbor Studio design system (`docs/ds/tokens.css` and `docs/ds/components.css`; dark
grounds, one forest-green accent, hairline borders) and use its typefaces Space Grotesk, Geist and
JetBrains Mono, bundled in `docs/fonts` under the SIL Open Font License. To preview the website locally,
copy `site/` into an empty folder and `docs/` into its `docs` subfolder, then open `index.html`.

## Menus and recent projects

On macOS the menus (File, Edit, Generators, Presets, View, Agent, Window, Help) are in the system menu bar with
the usual shortcuts (⌘N, ⌘O, ⌘S, ⇧⌘S, ⌘E, ⌘Z, ⇧⌘Z, ⌘Q); on Windows and Linux they are at the top of the
window. **File → Open recent** lists the last ten projects opened or saved (also those an agent opened or
saved), marks ones that were moved or deleted, and can be cleared. The list is kept in the settings folder
(macOS `~/Library/Application Support/Arbor Studio`, Windows `%APPDATA%\Arbor Studio`, Linux
`~/.config/arbor-studio`).

## Connect an agent

* Claude Code: `claude mcp add --transport http arbor-studio http://127.0.0.1:7878/mcp`
* stdio clients: `{"mcpServers": {"arbor-studio": {"command": "/path/to/arbor_studio", "args": ["--mcp-stdio"]}}}`

The window's **Agent → Connect a coding agent…** shows these with copy buttons.

## Tools

get_tree, get_parameter_reference, list_presets, load_preset, new_tree, add_generator, update_generator,
remove_generator, set_curve, list_nodes, edit_node, clear_node_edits, add_force, update_force, remove_force, set_pruning,
set_collision, set_triangle_budget, check_triangle_budget, set_growth, list_materials, add_material, update_material, remove_material, assign_material, set_material_blend, update_settings, randomize_seed, select_generator, set_view, get_stats, render_preview,
capture_window, export_tree, export_variations, save_project, open_project, undo, redo.

## Releases (maintainers)

The repository builds itself on GitHub: every change on `main` is compiled on Linux, macOS and Windows
(`.github/workflows/ci.yml`), and a version tag such as `v0.1.0` builds the downloads and creates the
release with them (`.github/workflows/release.yml`).

Two features link code from other repositories by path, expected beside this one: `material-studio`
(`../material-studio`, github.com/sandboxly/material-studio) and `langsommar`, the Game view
(`../gamedev/langsommar`, github.com/sandboxly/langsommar-render). CI and the Release workflow clone
them there with `ci/siblings.sh`, at the commits pinned in `ci/siblings.txt`; moving a pin is a commit
with its Cargo.lock. The packages carry the Game view's data (the sky's and the moon's files from
langsommar-render's `game/data`) in a `langsommar/` folder beside the program (Windows, Linux) or in
the app's Resources (macOS), where the program points the renderer at it.

The downloads are a disk image for macOS (`ArborStudio-macos-universal.dmg`), an installer for Windows
(`arbor_studio-windows-x86_64.msi`, made with WiX Toolset 5 from `windows/ArborStudio.wxs`) and a
`.tar.gz` for Linux. Running the Release workflow by hand with an existing tag rebuilds that version's
downloads.

macOS releases hold one `ArborStudio.app` for Apple silicon and Intel (`macos/bundle.sh` makes it,
`macos/dmg.sh` puts it on the disk image; both work locally:
`sh macos/bundle.sh target/release/arbor_studio <empty folder>`). They build with no setup and carry an ad-hoc signature, so Mac users confirm the first start once under System Settings >
Privacy & Security. To have them signed and notarised by Apple (opens with no warning), a paid Apple
Developer Program membership is needed. With the "Developer ID Application" certificate on your Mac, one
command sets everything up once the repository is on GitHub (it asks for your Apple Account email and an
app-specific password, checks them with Apple, and uploads only that certificate, encrypted):

    sh macos/setup-github-secrets.sh

It fills these repository secrets (Settings > Secrets and variables > Actions), which can also be set by
hand; the release does the rest:

* `MACOS_CERTIFICATE`: a "Developer ID Application" certificate (create it in Xcode > Settings > Accounts >
  Manage Certificates, or at developer.apple.com), exported from Keychain Access as .p12, then base64
  (`base64 -i cert.p12 | pbcopy`).
* `MACOS_CERTIFICATE_PASSWORD`: the password chosen when exporting the .p12.
* `APPLE_ID`: the Apple Account email of the membership.
* `APPLE_APP_PASSWORD`: an app-specific password for that account (account.apple.com > Sign-In and Security).
* `APPLE_TEAM_ID`: the 10-character team id (developer.apple.com > Account > Membership details).

Optional: `MACOS_BUNDLE_ID` (default `io.github.arbor-studio`) and an icon at `macos/AppIcon.icns`.

## Engine-neutral export

* **GLB (glTF 2.0)** and **OBJ + MTL**: Unity, Unreal, Godot, Blender. Metres, Y up.
* LOD meshes are named `<Tree>_LOD0..3` (the naming Unity and Unreal use for LOD groups). Every LOD is the
  same tree with less detail, so switching levels in an engine doesn't change the silhouette: each branch keeps
  its path (only the rings that shape it least are removed), thinner cross-sections are widened to keep their
  apparent thickness, and the leaves are an even subset of the full set, enlarged around their own centres
  so the crown keeps its outline and leaf area.
* GLB wind data: `TEXCOORD_1` (UV2) x = branch sway weight (0 at ground → 1 at tips), y = leaf flutter weight.
  `COLOR_0` holds the albedo colour times baked ambient occlusion (`ao_strength`), in LINEAR light as glTF
  requires: the picked (sRGB) colour, shading and AO are decoded on export, so an engine that multiplies its
  sRGB-decoded texture by it in linear light matches the viewport (until 2026-12-10 it held the sRGB values as they
  were, and tints came out far too pale in engines).
* **Crown lighting** (`crown_normals`, `crown_lobes`): leaf normals blended toward "out of the crown", the
  whole crown's ellipsoid (lobes 0) or each lobe of a smoothed leaf-density field (lobes 1). The light then
  gathers into a lit and a shaded side instead of breaking up per leaf. GLB also gets `_CROWN_DEPTH` (float,
  0 on the crown's shell, 1 at its core), so a shader can darken the core's ambient without touching the
  colours. Growth morph targets carry `NORMAL` and `_CROWN_DEPTH` deltas, so each stage is lit by its own crown.
* **Collision**: capsules fitted to the trunk and thick branches, exported as convex hulls. Naming `neutral`
  (`<Tree>_Collision_NN`), `unreal` (`UCX_<mesh>_NN`) or `godot` (`-convcolonly`); capsule data in GLB node
  extras and in the JSON file.
* **Growth animation** (Properties › Growth): the tree grows from a sprout to the mature tree on its own mesh,
  the whole tree at once, as trees grow (a young tree is a small tree in its mature proportions, with its branches; every stem keeps
  its shape and grows in size, branches come out of closed bark, leaves keep coming so the crown gets denser), with per-generator growth settings, through named stages (Sprout, Sapling, Young, Mature by default). GLB gets one morph target per keyframe, a
  one-bone skin (so engines that keep morph targets only on skinned meshes import them) and animations driving
  the morph weights: `Grow` plus one clip per stage. OBJ gets one file per stage; JSON the growth timing of every
  stem and leaf. Tested by importing in Godot 4 and Blender.
* **Triangle budgets** fit a level by fewer sides and rings and fewer (larger) leaves. With **keep leaves**
  (`set_triangle_budget` `keep_leaves`) the leaves are never thinned: the stems lose sides and rings, then the
  finest stems are drawn without bark while their leaves stay, which is what a distant conifer's needles hide anyway.
* **Variations**: `export_variations` (File menu too) writes several seeds of the species as `<Tree>_v01..`.
* **JSON**: the full skeleton (stem polylines with radii, leaf positions/directions/normals/sizes) plus the
  generator settings, for custom engines.

## Materials

Each tree has a material library. A material has a colour (or tint over a texture), an optional PNG/JPEG colour
texture and normal map, roughness, tiling for bark, alpha cut-out for leaf cards and a two-sided flag.
Assign one material to any number of generators; generators without one use the default bark/leaf colours.
GLB exports embed the textures; OBJ exports copy them next to the .obj and reference them from the .mtl.
For leaf textures with transparency, use leaf shape "card" and turn on cut-out. A leaf atlas (rectangles in
pixels of the texture, each with a pivot and a weight) makes every card show one leaf picture, picked at random,
with the picture's proportions and hanging from its pivot.

**Material Studio documents.** A material can instead be a [Material Studio](../material-studio) document
(`.msgraph`): **Use a document…** in the material's panel, or `material_studio: {document, resolution}` in
`add_material`/`update_material` (null unlinks). Arbor bakes the document itself with Material Studio's own crates
(`ms-graph`, `ms-engine`: the `collect_maps` its preview and exports read), at the document's size or the one
chosen for the tree, on a GPU device of its own (`src/msbake.rs`). The baked albedo (opacity in its alpha), normal
map and cut-out become the material's; every connected channel is baked (albedo, normal, roughness, metallic,
ao, height, emission, subsurface). Saving the document in Material Studio bakes it again and the viewport follows
within half a second; renders and exports over MCP bake any stale document first. Bakes live in the platform's
cache folder (macOS `~/Library/Caches/Arbor Studio/material-studio`, or `ARBOR_MS_CACHE`). GLB exports put the
document's ORM (ao, roughness, metallic) and emission in glTF's own slots and name the document, with its
subsurface and height maps, in the material's `extras.material_studio`; OBJ uses MTL's PBR keys. The
`material-studio` feature links github.com/sandboxly/material-studio, checked out beside this one as
`../material-studio` (`sh ci/siblings.sh` clones it). Cargo resolves path dependencies even for features
that are off, so `--no-default-features` still needs the checkout; it leaves the code out of the program.

Material gradients put several materials on one trunk, branch or root generator, blended along each stem, by
height in metres or by share of the tree's height, with a blend width, a noise mask and contrast (set_material_blend).
GLB keeps every material and stores the blend in TEXCOORD_2 (the formula is in the file's extras), or bakes the
transitions into plain materials (bake_material_blend); OBJ is always baked. DirectX-style normal maps are flipped
into glTF's convention in GLB files and marked normal_flip_green in the material's extras.

Bark textures wrap once around each stem per "around" tiling, and repeat along it once per local
circumference (× "along" tiling), so the image keeps its proportions on thick trunks and thin roots alike
(measured on the real bark surface, buttress flare included). At joints the collar between the opening and
the branch carries the branch's own texture, continued from the branch, so its bark flows into the
joint instead of being smeared between the parent's and the branch's unrelated coordinates.
Normal maps light the bark in the viewport (per pixel); `normal_strength` scales them and
`normal_flip_green` is for DirectX-style maps (glTF and the default expect OpenGL style, green = up).

The viewport has lighting switches (Unlit, Morning, Noon, Evening, Night) in its top-left corner; agents
use `set_view` `lighting`, and `render_preview` follows the window's choice or its own `lighting`.

**Game view** (the `langsommar` feature, on by default): the **Game** switch beside them draws the viewport with
Langsommar's own renderer, the game's `ls_render` crate (its `modelpreview`), in this process on a GPU device of
its own: the game's sky, sun at the hour on the slider, cascaded shadows, ambient occlusion, antialiasing and colour
grade, the tree on a patch of ground, one part per material wearing its maps (a Material Studio material's whole
bake). Agents use `set_view` `game_view` and `game_hour`; `capture_window` shows it. Not drawn yet: the per-vertex
colour (branch shading, leaf variation), leaves' backlight and wind. It links github.com/sandboxly/langsommar-render
(the renderer's crates, published from the game), checked out at `../gamedev/langsommar` (`sh ci/siblings.sh`;
`src/gamepreview.rs`). At runtime the renderer reads five files from its `game/data` (the milky way, stars,
clouds and the moon's two maps): a build from the checkouts finds them there, the packages carry them in a
`langsommar/` folder and point `LS_GAME_DIR` at it. Without them the view says why and keeps the editor's
drawing.

## Roots, forces, pruning and billboards

* **Roots** (generator kind `roots`, on a trunk): roots spread from the trunk base, sunk in by `buried`, and
  never rise out of the soil. Their `gravity` (0..1) is how steeply they head down: 0 runs along the ground
  surface, 1 dives straight down; they turn towards that pitch gradually, so they leave the trunk near the
  surface. Add branches under roots for side roots (the same gravity rule). The trunk's buttress flare forms ridges towards the roots.
* **Forces**: `direction` pushes all growth one way; `attractor` pulls towards (or, negative, pushes from) a point.
  Each generator's `force_response` scales the effect.
* **Pruning**: trims branches and leaves to a box or ellipsoid (trunk only cut at the top, roots never).
* **Billboard LOD (LOD 4)**: the tree pictured from 8 sides into an atlas, on four crossed two-faced cards.
  Exports add it as `_LOD4` (or `_Billboard`) and save `<name>_billboard.png` next to the file.

## Geometry control

* **Curves**: most settings can be shaped by a curve (value × curve). Along the parent: length, angle,
  thickness, density, angle/length variation, kink, broken branches, leaf size/fold/bend/face-up. Along the
  stem itself: thickness profile, taper strength, gravity, wiggle, jitter, force response, flute depth,
  flatten, bark lumps. Each curve can instead run up the whole tree's height (0 = ground, 1 = top), the
  same for every branch level. Taper example: `set_curve` curve `taper`, preset `ramp_up` = the trunk keeps
  its thickness low down and narrows towards the top (the tip still ends at the Taper setting). In the
  app: the small curve icon at the end of each setting's row opens a popup curve editor (switch the curve
  on, pick the x axis, drag points, double-click to add, right-click to remove); the icon turns green when
  a curve is on.
* **Spine**: kink, jitter, spacing in metres (`interval`) instead of a count, and splitting (`splits`, `split_at`,
  `split_angle`): each stem of a trunk, branch or root generator divides into 2-5 leaders that share its wood,
  taper to thin tips and carry the children above the split.
* **Skin**: flutes, flatten, bark lumps, weld (collar where a branch meets its parent), broken branch stubs.
* **Leaves**: fold, curl, face the sky, or your own OBJ model (`leaf_shape: mesh`, `leaf_mesh`).
* **Buds, blossoms and fruit**: your own GLB model with its material and textures, at every stem tip or along the stems
  (`add_generator` kinds `buds`, `blossoms`, `fruit`; `leaf_mesh`, `at_tip`; `src/organ.rs`).
* **Node editing**: pick "Branches" in the toolbar and click one branch to delete it or change its length,
  thickness, angle and rotation (`list_nodes` / `edit_node`).
* **Tree**: age (growth stage), fallen leaves (season), autumn colours, ambient occlusion.
* **Branch joints** (`join_branches`, `join_method`): `stitch` cuts an opening in the parent that fits the
  whole branch base and stitches it to the branch (one watertight mesh); `weld` leaves the parent whole and
  wraps the branch base onto its surface with a curved fillet whose normals, colour and wind blend into the
  parent (the welding approach production tree tools describe; fewer triangles). Weld amount widens either.

## License

MIT, see `LICENSE`.
