//! `vrchat-toolkit stats`: VRChat's avatar performance statistics and the rank they imply.
//!
//! Everything here comes out of the bundle alone: no VRChat account, no network, no Unity. The
//! limits are VRChat's published ones ([`LIMITS`]), copied row for row; a stat without a
//! measurable source is reported as `null` rather than guessed.

use crate::error::{Classify, Result};
use crate::input::Source;
use crate::output::{Lines, Payload};
use anyhow::Context;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use unity_asset_io::{Bundle, Val};
use unity_asset_model::classes::avatar::Avatar;
use unity_asset_model::classes::ids;
use unity_asset_model::classes::material::Material;
use unity_asset_model::classes::mesh::Mesh;
use unity_asset_model::classes::mono_behaviour::MonoBehaviour;
use unity_asset_model::classes::renderer::Renderer;
use unity_asset_model::classes::texture::Texture2D;
use unity_asset_model::math::{Mat4, Vec3};
use unity_asset_model::scene::{ComponentRef, Scene};
use unity_asset_model::{Object, PPtr, Resolver};

/// Where the limits come from: the only page this file quotes.
const LIMITS: &str = "https://creators.vrchat.com/avatars/avatar-performance-ranking-system/";

/// `MonoScript` (class 115): the object that names a `MonoBehaviour`'s script class.
const MONO_SCRIPT: i32 = 115;

/// `ParticleSystemRenderer.m_RenderMode` for a mesh particle (0 billboard, 4 mesh, ...).
const PARTICLE_MESH_RENDER_MODE: i64 = 4;

/// Footnote 2 of the page: `VRCRaycast` components have a hard cap of 80 on every platform.
const RAYCAST_CAP: f64 = 80.0;

/// Slack for the `f32` limits compared as `f64`: 2.5 must not rank as 2.5000001.
const EPSILON: f64 = 1e-4;

/// A Performance Rank: the four documented limits and the unbounded failure above them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Rank {
    /// Within the Excellent limit.
    Excellent,
    /// Above Excellent, within Good.
    Good,
    /// Above Good, within Medium.
    Medium,
    /// Above Medium, within Poor.
    Poor,
    /// Above the Poor limit.
    VeryPoor,
}

impl Rank {
    /// The name VRChat prints.
    fn name(self) -> &'static str {
        match self {
            Rank::Excellent => "Excellent",
            Rank::Good => "Good",
            Rank::Medium => "Medium",
            Rank::Poor => "Poor",
            Rank::VeryPoor => "Very Poor",
        }
    }

    /// The column of the table this rank's limit is in (Very Poor has none).
    fn index(self) -> usize {
        match self {
            Rank::Excellent => 0,
            Rank::Good => 1,
            Rank::Medium => 2,
            Rank::Poor => 3,
            Rank::VeryPoor => 4,
        }
    }

    /// The rank of column `index` (0 = Excellent .. 3 = Poor).
    fn from_index(index: usize) -> Rank {
        match index {
            0 => Rank::Excellent,
            1 => Rank::Good,
            2 => Rank::Medium,
            3 => Rank::Poor,
            _ => Rank::VeryPoor,
        }
    }
}

/// The limits of one stat: one entry per column, Excellent first, Poor last.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Limits {
    /// A single number per rank; `Texture Memory` is in MB, the rest are counts.
    Count([f64; 4]),
    /// A box per rank, `width × height × depth` in metres; each axis is compared on its own.
    Size([[f64; 3]; 4]),
    /// A switch per rank (the particle rows read `False | False | True | True`).
    Flag([bool; 4]),
}

/// One stat as measured from the bundle, in the shape of its row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Measured {
    /// A count (triangles, bones, MB for `Texture Memory`).
    Count(f64),
    /// A box, `width × height × depth` in metres.
    Size([f64; 3]),
    /// A switch.
    Flag(bool),
}

/// One row of one table.
struct Row {
    /// The stat name, exactly as the table spells it.
    name: &'static str,
    /// The four documented limits.
    limits: Limits,
}

/// A numeric row.
const fn count(name: &'static str, limits: [f64; 4]) -> Row {
    Row {
        name,
        limits: Limits::Count(limits),
    }
}

/// A `Bounds Size` row.
const fn size(name: &'static str, limits: [[f64; 3]; 4]) -> Row {
    Row {
        name,
        limits: Limits::Size(limits),
    }
}

/// A `False | False | True | True` row.
const fn flag(name: &'static str, limits: [bool; 4]) -> Row {
    Row {
        name,
        limits: Limits::Flag(limits),
    }
}

/// VRChat's PC limits, copied row for row from the official table.
///
/// Source: <https://creators.vrchat.com/avatars/avatar-performance-ranking-system/> (fetched
/// 2026-12-11, the "PC Limits" table). Columns are Excellent, Good, Medium, Poor; a stat above
/// the Poor limit is Very Poor, which is unbounded. `Bounds Size` is a box (each axis is
/// compared against the same axis of the limit), `Particle Trails Enabled` and
/// `Particle Collision Enabled` are switches, everything else is a count.
const PC: &[Row] = &[
    count("Triangles", [32000.0, 70000.0, 70000.0, 70000.0]),
    size(
        "Bounds Size",
        [
            [2.5, 2.5, 2.5],
            [4.0, 4.0, 4.0],
            [5.0, 6.0, 5.0],
            [5.0, 6.0, 5.0],
        ],
    ),
    count("Texture Memory", [40.0, 75.0, 110.0, 150.0]),
    count("Skinned Meshes", [1.0, 2.0, 8.0, 16.0]),
    count("Basic Meshes", [4.0, 8.0, 16.0, 24.0]),
    count("Material Slots", [4.0, 8.0, 16.0, 32.0]),
    count("PhysBones Components", [4.0, 8.0, 16.0, 32.0]),
    count("PhysBones Affected Transforms", [16.0, 64.0, 128.0, 256.0]),
    count("PhysBones Colliders", [4.0, 8.0, 16.0, 32.0]),
    count(
        "PhysBones Collision Check Count",
        [32.0, 128.0, 256.0, 512.0],
    ),
    count("Contacts", [8.0, 16.0, 24.0, 32.0]),
    count("Constraint Count", [100.0, 250.0, 300.0, 350.0]),
    count("Constraint Depth", [20.0, 50.0, 80.0, 100.0]),
    count("Animators", [1.0, 4.0, 16.0, 32.0]),
    count("Bones", [75.0, 150.0, 256.0, 400.0]),
    count("Lights", [0.0, 0.0, 0.0, 1.0]),
    count("Particle Systems", [0.0, 4.0, 8.0, 16.0]),
    count("Total Particles Active", [0.0, 300.0, 1000.0, 2500.0]),
    count("Mesh Particle Active Polys", [0.0, 1000.0, 2000.0, 5000.0]),
    flag("Particle Trails Enabled", [false, false, true, true]),
    flag("Particle Collision Enabled", [false, false, true, true]),
    count("Trail Renderers", [1.0, 2.0, 4.0, 8.0]),
    count("Line Renderers", [1.0, 2.0, 4.0, 8.0]),
    count("Raycasts", [1.0, 4.0, 8.0, 15.0]),
    count("Cloths", [0.0, 1.0, 1.0, 1.0]),
    count("Total Cloth Vertices", [0.0, 50.0, 100.0, 200.0]),
    count("Physics Colliders", [0.0, 1.0, 8.0, 8.0]),
    count("Physics Rigidbodies", [0.0, 1.0, 8.0, 8.0]),
    count("Audio Sources", [1.0, 4.0, 8.0, 8.0]),
    count(
        "Face Tracking Operations",
        [2000.0, 4000.0, 8000.0, 16000.0],
    ),
    count("Forwarded Parameters", [10.0, 20.0, 30.0, 40.0]),
];

/// VRChat's mobile limits (Android, iOS, Meta Quest), copied row for row from its own table.
///
/// Source: <https://creators.vrchat.com/avatars/avatar-performance-ranking-system/> (fetched
/// 2026-12-11, the "Mobile Limits" table). Same columns as [`PC`]; the mobile table has no
/// rows for the components mobile disables (lights, cloths, physics, audio), so those cannot
/// rank a mobile avatar.
const MOBILE: &[Row] = &[
    count("Triangles", [7500.0, 10000.0, 15000.0, 20000.0]),
    size(
        "Bounds Size",
        [
            [2.5, 2.5, 2.5],
            [4.0, 4.0, 4.0],
            [5.0, 6.0, 5.0],
            [5.0, 6.0, 5.0],
        ],
    ),
    count("Texture Memory", [10.0, 18.0, 25.0, 40.0]),
    count("Skinned Meshes", [1.0, 1.0, 2.0, 2.0]),
    count("Basic Meshes", [1.0, 1.0, 2.0, 2.0]),
    count("Material Slots", [1.0, 1.0, 2.0, 4.0]),
    count("Animators", [1.0, 1.0, 1.0, 2.0]),
    count("Bones", [75.0, 90.0, 150.0, 150.0]),
    count("PhysBones Components", [0.0, 4.0, 6.0, 8.0]),
    count("PhysBones Affected Transforms", [0.0, 16.0, 32.0, 64.0]),
    count("PhysBones Colliders", [0.0, 4.0, 8.0, 16.0]),
    count("PhysBones Collision Check Count", [0.0, 16.0, 32.0, 64.0]),
    count("Contacts", [2.0, 4.0, 8.0, 16.0]),
    count("Constraint Count", [30.0, 60.0, 120.0, 150.0]),
    count("Constraint Depth", [5.0, 15.0, 35.0, 50.0]),
    count("Particle Systems", [0.0, 0.0, 0.0, 2.0]),
    count("Total Particles Active", [0.0, 0.0, 0.0, 200.0]),
    count("Mesh Particle Active Polys", [0.0, 0.0, 0.0, 400.0]),
    flag("Particle Trails Enabled", [false, false, false, true]),
    flag("Particle Collision Enabled", [false, false, false, true]),
    count("Trail Renderers", [0.0, 0.0, 0.0, 1.0]),
    count("Line Renderers", [0.0, 0.0, 0.0, 1.0]),
    count("Raycasts", [1.0, 2.0, 4.0, 8.0]),
    count(
        "Face Tracking Operations",
        [2000.0, 4000.0, 8000.0, 16000.0],
    ),
    count("Forwarded Parameters", [10.0, 20.0, 30.0, 40.0]),
];

/// The stats a bundle cannot answer, in the tables' spelling: this one needs VRChat's own
/// face-tracking data.
const UNREADABLE: [&str; 1] = ["Face Tracking Operations"];

/// The stats this command estimates instead of measuring.
const ESTIMATED: [&str; 2] = ["PhysBones Collision Check Count", "Forwarded Parameters"];

/// The stats whose official definition had to be read one way to be counted at all, with that
/// reading. The page defines neither of these two closely enough to count them as they stand.
const ASSUMPTIONS: [(&str, &str); 2] = [
    (
        "Raycasts",
        "counted as VRCRaycast components (the page does not say whether it counts rays or components)",
    ),
    (
        "Forwarded Parameters",
        "counted as the distinct non-empty parameter names VRChat components write (the page does not define the stat)",
    ),
];

/// The platform whose table to consult.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    /// The PC table.
    Pc,
    /// The mobile table.
    Mobile,
}

impl Platform {
    /// The rows of this platform's table, in the page's order.
    fn table(self) -> &'static [Row] {
        match self {
            Platform::Pc => PC,
            Platform::Mobile => MOBILE,
        }
    }

    /// The key this platform has in the `--json` document.
    fn key(self) -> &'static str {
        match self {
            Platform::Pc => "pc",
            Platform::Mobile => "mobile",
        }
    }
}

/// Every row of the two tables, PC order first (the PC table is the superset).
fn all_rows() -> Vec<&'static Row> {
    let mut rows: Vec<&'static Row> = PC.iter().collect();
    rows.extend(
        MOBILE
            .iter()
            .filter(|m| !PC.iter().any(|p| p.name == m.name)),
    );
    rows
}

/// The row of `platform`'s table for `name`.
fn row_for(platform: Platform, name: &str) -> Option<&'static Row> {
    platform.table().iter().find(|r| r.name == name)
}

/// The rank `value` alone gives: the first rank whose limit it does not exceed, else Very Poor.
///
/// A value whose shape does not match the row (a count against a switch, say) matches no limit
/// and ranks Very Poor: the shapes come from the same name in both tables, so this cannot
/// happen for a stat this command measures.
fn rank_of(limits: &Limits, value: &Measured) -> Rank {
    let within = |index: usize| match (limits, value) {
        (Limits::Count(limits), Measured::Count(value)) => *value <= limits[index] + EPSILON,
        (Limits::Size(limits), Measured::Size(value)) => {
            (0..3).all(|axis| value[axis] <= limits[index][axis] + EPSILON)
        }
        // `False` is within the Excellent limit, `True` within the first rank that allows it.
        (Limits::Flag(limits), Measured::Flag(value)) => !*value || limits[index],
        _ => false,
    };
    (0..4)
        .find(|index| within(*index))
        .map_or(Rank::VeryPoor, Rank::from_index)
}

/// The overall rank of a platform: the worst single stat, as the page defines it.
fn overall(platform: Platform, stats: &Stats) -> (Rank, Option<&'static str>) {
    let mut rank = Rank::Excellent;
    let mut worst = None;
    for row in platform.table() {
        let Some(value) = stats.measured(row.name) else {
            continue;
        };
        let one = rank_of(&row.limits, &value);
        if one > rank {
            rank = one;
            worst = Some(row.name);
        }
    }
    (rank, worst)
}

/// The switch as the tables spell it.
fn flag_text(value: bool) -> &'static str {
    if value {
        "True"
    } else {
        "False"
    }
}

/// A count without a fractional part, as tables and terminals show it.
fn count_text(value: f64) -> String {
    if (value - value.round()).abs() < 1e-9 {
        format!("{:.0}", value)
    } else {
        format!("{value:.1}")
    }
}

/// A box as `WxHxD`, two decimals.
fn box_text(size: &[f64; 3]) -> String {
    format!("{:.2}x{:.2}x{:.2}", size[0], size[1], size[2])
}

/// One column of a row, as text.
fn limit_text(limits: &Limits, index: usize) -> String {
    match limits {
        Limits::Count(limits) => count_text(limits[index]),
        Limits::Size(limits) => box_text(&limits[index]),
        Limits::Flag(limits) => flag_text(limits[index]).to_owned(),
    }
}

/// The stat as the text output prints it (`Texture Memory` carries its unit).
fn value_text(name: &str, value: &Measured) -> String {
    match value {
        Measured::Count(value) if name == "Texture Memory" => format!("{value:.1} MB"),
        Measured::Count(value) => count_text(*value),
        Measured::Size(size) => format!("{} m", box_text(size)),
        Measured::Flag(value) => flag_text(*value).to_owned(),
    }
}

/// `-> Medium (Poor limit 16)`: the rank this stat alone gives and the next limit it would
/// cross. Above Poor there is no next limit, so the Poor one is named instead.
fn rank_text(row: &Row, value: &Measured) -> String {
    let rank = rank_of(&row.limits, value);
    if let (Limits::Flag(_), Measured::Flag(flag)) = (&row.limits, value) {
        return format!("-> {} ({})", rank.name(), flag_text(*flag));
    }
    match rank {
        Rank::Poor | Rank::VeryPoor => format!(
            "-> {} (Poor limit {})",
            rank.name(),
            limit_text(&row.limits, 3)
        ),
        _ => {
            let next = rank.index() + 1;
            format!(
                "-> {} ({} limit {})",
                rank.name(),
                Rank::from_index(next).name(),
                limit_text(&row.limits, next)
            )
        }
    }
}

/// The value as the `--json` document stores it: a number, a box string, a switch, or `null`.
fn value_json(value: Option<Measured>) -> Value {
    match value {
        None => Value::Null,
        Some(Measured::Count(value)) if (value - value.round()).abs() < 1e-9 => {
            json!(value.round() as i64)
        }
        Some(Measured::Count(value)) => json!(value),
        Some(Measured::Size(size)) => json!(box_text(&size)),
        Some(Measured::Flag(value)) => json!(value),
    }
}

/// Everything one bundle says about the avatar's performance.
#[derive(Debug, Default)]
struct Stats {
    triangles: f64,
    bounds: Option<[f64; 3]>,
    texture_mb: f64,
    skinned_meshes: f64,
    basic_meshes: f64,
    material_slots: f64,
    animators: f64,
    bones: f64,
    physbones_components: f64,
    physbones_affected: f64,
    physbones_colliders: f64,
    physbones_checks: f64,
    contacts: f64,
    constraint_count: f64,
    constraint_depth: f64,
    lights: f64,
    particle_systems: f64,
    particles_active: f64,
    mesh_particle_polys: f64,
    particle_trails: bool,
    particle_collision: bool,
    trail_renderers: f64,
    line_renderers: f64,
    raycasts: f64,
    cloths: f64,
    cloth_vertices: f64,
    physics_colliders: f64,
    physics_rigidbodies: f64,
    audio_sources: f64,
    /// Distinct non-empty parameter names the avatar's components write.
    forwarded_parameters: f64,
    /// `MonoBehaviour`s whose `m_Script` named no class: their stats are missing, not zero.
    unknown_scripts: u32,
}

impl Stats {
    /// One stat by the name the tables use, or `None` when a bundle cannot answer it.
    fn measured(&self, name: &str) -> Option<Measured> {
        if UNREADABLE.contains(&name) {
            return None;
        }
        Some(match name {
            "Triangles" => Measured::Count(self.triangles),
            "Bounds Size" => Measured::Size(self.bounds?),
            "Texture Memory" => Measured::Count(self.texture_mb),
            "Skinned Meshes" => Measured::Count(self.skinned_meshes),
            "Basic Meshes" => Measured::Count(self.basic_meshes),
            "Material Slots" => Measured::Count(self.material_slots),
            "PhysBones Components" => Measured::Count(self.physbones_components),
            "PhysBones Affected Transforms" => Measured::Count(self.physbones_affected),
            "PhysBones Colliders" => Measured::Count(self.physbones_colliders),
            "PhysBones Collision Check Count" => Measured::Count(self.physbones_checks),
            "Contacts" => Measured::Count(self.contacts),
            "Constraint Count" => Measured::Count(self.constraint_count),
            "Constraint Depth" => Measured::Count(self.constraint_depth),
            "Animators" => Measured::Count(self.animators),
            "Bones" => Measured::Count(self.bones),
            "Lights" => Measured::Count(self.lights),
            "Particle Systems" => Measured::Count(self.particle_systems),
            "Total Particles Active" => Measured::Count(self.particles_active),
            "Mesh Particle Active Polys" => Measured::Count(self.mesh_particle_polys),
            "Particle Trails Enabled" => Measured::Flag(self.particle_trails),
            "Particle Collision Enabled" => Measured::Flag(self.particle_collision),
            "Trail Renderers" => Measured::Count(self.trail_renderers),
            "Line Renderers" => Measured::Count(self.line_renderers),
            "Raycasts" => Measured::Count(self.raycasts),
            "Cloths" => Measured::Count(self.cloths),
            "Total Cloth Vertices" => Measured::Count(self.cloth_vertices),
            "Physics Colliders" => Measured::Count(self.physics_colliders),
            "Physics Rigidbodies" => Measured::Count(self.physics_rigidbodies),
            "Audio Sources" => Measured::Count(self.audio_sources),
            "Forwarded Parameters" => Measured::Count(self.forwarded_parameters),
            _ => return None,
        })
    }
}

/// What the walk found: the scope it used and the numbers.
struct Analysis {
    /// `"avatar"` when an Animator's avatar root was found, else `"bundle"`.
    scope: &'static str,
    /// The measured statistics.
    stats: Stats,
}

/// The triangles and the local bounds of one mesh, cached across renderers.
#[derive(Clone, Copy, Debug)]
struct MeshInfo {
    triangles: u32,
    vertices: u32,
    center: Vec3,
    extent: Vec3,
}

/// An axis-aligned box under construction.
#[derive(Clone, Copy, Debug)]
struct Bounds {
    min: Vec3,
    max: Vec3,
}

impl Bounds {
    /// Grow the box by the eight corners of `center ± extent`, passed through `world`.
    fn grow(&mut self, world: &Mat4, center: Vec3, extent: Vec3) {
        for corner in 0..8 {
            let point = Vec3::new(
                center.x + if corner & 1 == 0 { -extent.x } else { extent.x },
                center.y + if corner & 2 == 0 { -extent.y } else { extent.y },
                center.z + if corner & 4 == 0 { -extent.z } else { extent.z },
            );
            let point = world.transform_point(point);
            if !point.is_finite() {
                continue;
            }
            self.min = Vec3::new(
                self.min.x.min(point.x),
                self.min.y.min(point.y),
                self.min.z.min(point.z),
            );
            self.max = Vec3::new(
                self.max.x.max(point.x),
                self.max.y.max(point.y),
                self.max.z.max(point.z),
            );
        }
    }

    /// The box that holds both.
    fn union(self, other: Bounds) -> Bounds {
        Bounds {
            min: Vec3::new(
                self.min.x.min(other.min.x),
                self.min.y.min(other.min.y),
                self.min.z.min(other.min.z),
            ),
            max: Vec3::new(
                self.max.x.max(other.max.x),
                self.max.y.max(other.max.y),
                self.max.z.max(other.max.z),
            ),
        }
    }

    /// `width × height × depth` in metres.
    fn size(self) -> [f64; 3] {
        [
            f64::from(self.max.x - self.min.x),
            f64::from(self.max.y - self.min.y),
            f64::from(self.max.z - self.min.z),
        ]
    }
}

/// The scene node of the Animator that uses the avatar `path_id`.
fn animator_root(resolver: &Resolver<'_>, scene: &Scene, path_id: i64) -> Option<usize> {
    scene.nodes.iter().find_map(|n| {
        let animator = scene.animator(resolver, n.index).ok()??;
        let target = resolver.resolve(n.file_index, animator.avatar).ok()?;
        (target.path_id() == path_id).then_some(n.index)
    })
}

/// The node a pointer names, when it names a Transform or a GameObject.
fn node_of(resolver: &Resolver<'_>, scene: &Scene, from_file: usize, ptr: PPtr) -> Option<usize> {
    if ptr.is_null() {
        return None;
    }
    let object = resolver.resolve(from_file, ptr).ok()?;
    match object.class_id() {
        ids::TRANSFORM | ids::RECT_TRANSFORM => {
            scene.by_transform(object.file_index, object.path_id())
        }
        ids::GAME_OBJECT => scene.by_game_object(object.file_index, object.path_id()),
        _ => None,
    }
}

/// The first of `names` the field tree has.
///
/// The bundle typetrees spell some structured fields with and without the `m_` prefix
/// (`m_InitialModule` / `InitialModule`), so both spellings are tried.
fn field_any<'a>(tree: &'a Val, names: &[&str]) -> Option<&'a Val> {
    names.iter().find_map(|name| tree.get(name))
}

/// A whole-number field, whatever the width Unity stored it in.
fn int_any(tree: &Val, names: &[&str]) -> Option<i64> {
    field_any(tree, names).and_then(Val::as_i64)
}

/// Whether `enabled` is set inside one of `modules`.
fn enabled_any(tree: &Val, modules: &[&str]) -> bool {
    field_any(tree, modules)
        .and_then(|module| field_any(module, &["enabled", "m_Enabled"]))
        .and_then(Val::as_bool)
        .unwrap_or(false)
}

/// Every pointer in the tree, including the nested ones (`constraint.m_Sources[0].m_Source`).
fn collect_ptrs(tree: &Val, out: &mut Vec<PPtr>) {
    match tree {
        Val::Obj(fields) => {
            if let Some((file, path)) = tree.pptr() {
                if path != 0 {
                    out.push(PPtr {
                        file_id: file as i32,
                        path_id: path,
                    });
                }
            } else {
                for (_, value) in fields {
                    collect_ptrs(value, out);
                }
            }
        }
        Val::Arr(items) => {
            for item in items {
                collect_ptrs(item, out);
            }
        }
        _ => {}
    }
}

/// The parse tree of a component, or `None` when it cannot be read.
fn tree(resolver: &Resolver<'_>, component: &ComponentRef) -> Option<Val> {
    resolver
        .find(component.file_index, component.path_id)?
        .read()
        .ok()
}

/// `maxNumParticles` of a `ParticleSystem` tree.
fn initial_max(tree: &Val) -> f64 {
    field_any(tree, &["m_InitialModule", "InitialModule"])
        .and_then(|initial| int_any(initial, &["maxNumParticles", "m_MaxNumParticles"]))
        .map_or(0.0, |n| n as f64)
}

/// The triangles and local bounds of a mesh, read once.
fn mesh_info(
    object: &Object<'_>,
    cache: &mut HashMap<(usize, i64), Option<MeshInfo>>,
) -> Option<MeshInfo> {
    let key = (object.file_index, object.path_id());
    if let Some(cached) = cache.get(&key) {
        return *cached;
    }
    let info = object.typed::<Mesh>().ok().map(|mesh| MeshInfo {
        triangles: mesh
            .sub_meshes
            .iter()
            .map(|sub| sub.index_count / 3)
            .sum::<u32>(),
        vertices: mesh.vertex_data.vertex_count,
        center: mesh.local_aabb.center,
        extent: mesh.local_aabb.extent,
    });
    cache.insert(key, info);
    info
}

/// The class name a `MonoBehaviour`'s `m_Script` names (`VRCPhysBone`, `ParentConstraint`).
fn script_class(resolver: &Resolver<'_>, from_file: usize, mono: &MonoBehaviour) -> Option<String> {
    let script = resolver.resolve(from_file, mono.script).ok()?;
    if script.class_id() != MONO_SCRIPT {
        return None;
    }
    let tree = script.read().ok()?;
    let class = tree.get("m_ClassName").and_then(Val::as_str)?;
    if class.is_empty() {
        return None;
    }
    Some(class.to_owned())
}

/// What a resolved `MonoBehaviour` class contributes, by the class name alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Script {
    /// A `VRCPhysBone`: a component, and a root to follow.
    PhysBone,
    /// A `VRCPhysBoneCollider`.
    PhysBoneCollider,
    /// A `VRCContactSender` or `VRCContactReceiver`.
    Contact,
    /// A `VRCRaycast` (VRChat's own raycast component, capped at 80 per avatar).
    Raycast,
    /// Any class whose name ends in `Constraint`.
    Constraint,
    /// Anything else: it counts nothing here.
    Other,
}

/// The counter `class` feeds. Only a resolved class name counts, exactly like the other
/// VRChat components; an unresolvable one never reaches this function.
fn script_kind(class: &str) -> Script {
    match class {
        "VRCPhysBone" => Script::PhysBone,
        "VRCPhysBoneCollider" => Script::PhysBoneCollider,
        "VRCContactSender" | "VRCContactReceiver" => Script::Contact,
        "VRCRaycast" => Script::Raycast,
        _ if class.ends_with("Constraint") => Script::Constraint,
        _ => Script::Other,
    }
}

/// The name a component stores in its `parameter` field: VRChat's PhysBones and Contacts both
/// write one (a few bundle versions spell the field `m_Parameter`). Untrimmed on purpose:
/// [`forwarded_parameters`] does the trimming.
fn parameter_name(mono: &MonoBehaviour) -> Option<&str> {
    mono.field("parameter")
        .or_else(|| mono.field("m_Parameter"))
        .and_then(Val::as_str)
}

/// The animator parameters an avatar forwards: every name its components wrote in `parameter`,
/// trimmed, blanks dropped, de-duplicated across the avatar.
fn forwarded_parameters<'a>(written: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    written
        .into_iter()
        .filter_map(|name| {
            let name = name.trim();
            (!name.is_empty()).then(|| name.to_owned())
        })
        .collect()
}

/// One PhysBone: the root it drives and the subtrees it ignores.
struct PhysBone {
    /// Scene node of the root transform.
    root: usize,
    /// Scene nodes whose subtrees are ignored.
    ignored: BTreeSet<usize>,
}

/// The longest chain of constraints that ends anywhere: `depth(n) = 1 + max(depth(target))`
/// over the targets another constraint constrains. A cycle stops there instead of recursing.
fn constraint_depth(edges: &BTreeMap<usize, Vec<usize>>, constrained: &BTreeSet<usize>) -> usize {
    fn depth(
        node: usize,
        edges: &BTreeMap<usize, Vec<usize>>,
        constrained: &BTreeSet<usize>,
        memo: &mut HashMap<usize, usize>,
        visiting: &mut BTreeSet<usize>,
    ) -> usize {
        if let Some(done) = memo.get(&node) {
            return *done;
        }
        if !visiting.insert(node) {
            return 0;
        }
        let below = edges
            .get(&node)
            .into_iter()
            .flatten()
            .filter(|target| constrained.contains(target))
            .map(|target| depth(*target, edges, constrained, memo, visiting))
            .max()
            .unwrap_or(0);
        visiting.remove(&node);
        let total = below + 1;
        memo.insert(node, total);
        total
    }

    let mut memo = HashMap::new();
    let mut visiting = BTreeSet::new();
    constrained
        .iter()
        .map(|node| depth(*node, edges, constrained, &mut memo, &mut visiting))
        .max()
        .unwrap_or(0)
}

/// Count the objects that belong to the avatar and fill in [`Stats`].
fn collect(
    resolver: &Resolver<'_>,
    scene: &Scene,
    nodes: &BTreeSet<usize>,
    avatar: Option<&Object<'_>>,
) -> Stats {
    let mut stats = Stats::default();
    let mut meshes: HashMap<(usize, i64), Option<MeshInfo>> = HashMap::new();
    let mut materials: BTreeSet<(usize, i64)> = BTreeSet::new();
    let mut bones: BTreeSet<(usize, i64)> = BTreeSet::new();
    let mut bounds: Option<Bounds> = None;
    let mut constrained: BTreeSet<usize> = BTreeSet::new();
    let mut edges: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut physbones: Vec<PhysBone> = Vec::new();
    let mut collider_nodes: Vec<usize> = Vec::new();
    let mut cloth_nodes: Vec<usize> = Vec::new();
    // Every parameter name a component wrote, raw: trimmed and de-duplicated at the end.
    let mut written: Vec<String> = Vec::new();

    for &index in nodes {
        let node = &scene.nodes[index];
        for component in &node.components {
            match component.class_id {
                ids::MESH_RENDERER | ids::SKINNED_MESH_RENDERER => {
                    let Some(object) = resolver.find(component.file_index, component.path_id)
                    else {
                        continue;
                    };
                    let Ok(renderer) = object.typed::<Renderer>() else {
                        continue;
                    };
                    if renderer.is_skinned() {
                        stats.skinned_meshes += 1.0;
                    } else {
                        stats.basic_meshes += 1.0;
                    }
                    stats.material_slots += renderer.materials.len() as f64;
                    for material in &renderer.materials {
                        if let Ok(target) = resolver.resolve(object.file_index, *material) {
                            materials.insert((target.file_index, target.path_id()));
                        }
                    }
                    if renderer.is_skinned() {
                        for bone in &renderer.bones {
                            if let Ok(target) = resolver.resolve(object.file_index, *bone) {
                                bones.insert((target.file_index, target.path_id()));
                            }
                        }
                    }
                    let mesh = if renderer.is_skinned() {
                        renderer.mesh
                    } else {
                        scene
                            .mesh_filter(resolver, index)
                            .ok()
                            .flatten()
                            .map(|filter| filter.mesh)
                            .filter(|ptr| !ptr.is_null())
                    };
                    let Some(mesh) = mesh else {
                        continue;
                    };
                    let Ok(mesh_object) = resolver.resolve(object.file_index, mesh) else {
                        continue;
                    };
                    let Some(info) = mesh_info(&mesh_object, &mut meshes) else {
                        continue;
                    };
                    stats.triangles += f64::from(info.triangles);
                    let (center, extent) = match renderer.aabb {
                        Some(aabb) => (aabb.center, aabb.extent),
                        None => (info.center, info.extent),
                    };
                    let mut grown = Bounds {
                        min: Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
                        max: Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY),
                    };
                    grown.grow(&node.world_matrix, center, extent);
                    if grown.min.is_finite() && grown.max.is_finite() {
                        bounds = Some(match bounds {
                            Some(current) => current.union(grown),
                            None => grown,
                        });
                    }
                }
                ids::ANIMATOR => stats.animators += 1.0,
                ids::MONO_BEHAVIOUR => {
                    let Some(object) = resolver.find(component.file_index, component.path_id)
                    else {
                        continue;
                    };
                    let Ok(mono) = object.typed::<MonoBehaviour>() else {
                        continue;
                    };
                    let Some(class) = script_class(resolver, object.file_index, &mono) else {
                        stats.unknown_scripts += 1;
                        continue;
                    };
                    if let Some(name) = parameter_name(&mono) {
                        written.push(name.to_owned());
                    }
                    match script_kind(&class) {
                        Script::PhysBone => {
                            stats.physbones_components += 1.0;
                            physbones.push(physbone(
                                resolver,
                                scene,
                                index,
                                object.file_index,
                                &mono,
                            ));
                        }
                        Script::PhysBoneCollider => {
                            stats.physbones_colliders += 1.0;
                            collider_nodes.push(index);
                        }
                        Script::Contact => stats.contacts += 1.0,
                        Script::Raycast => stats.raycasts += 1.0,
                        Script::Constraint => {
                            stats.constraint_count += 1.0;
                            constrained.insert(index);
                            edges.entry(index).or_default().extend(targets(
                                resolver,
                                scene,
                                object.file_index,
                                &mono,
                            ));
                        }
                        Script::Other => {}
                    }
                }
                _ => match component.class_name.as_str() {
                    "Light" => stats.lights += 1.0,
                    "TrailRenderer" => stats.trail_renderers += 1.0,
                    "LineRenderer" => stats.line_renderers += 1.0,
                    "Rigidbody" => stats.physics_rigidbodies += 1.0,
                    "AudioSource" => stats.audio_sources += 1.0,
                    "BoxCollider" | "SphereCollider" | "CapsuleCollider" | "MeshCollider"
                    | "TerrainCollider" => stats.physics_colliders += 1.0,
                    "Cloth" => {
                        stats.cloths += 1.0;
                        // A Cloth stores no vertex list: it simulates the vertices of the
                        // SkinnedMeshRenderer on the same GameObject, so count those (below).
                        cloth_nodes.push(index);
                    }
                    "ParticleSystem" => {
                        stats.particle_systems += 1.0;
                        if let Some(tree) = tree(resolver, component) {
                            stats.particles_active += initial_max(&tree);
                            stats.particle_trails |=
                                enabled_any(&tree, &["m_TrailModule", "TrailModule"]);
                            stats.particle_collision |=
                                enabled_any(&tree, &["m_CollisionModule", "CollisionModule"]);
                        }
                    }
                    "ParticleSystemRenderer" => {
                        let Some(tree) = tree(resolver, component) else {
                            continue;
                        };
                        let mode =
                            field_any(&tree, &["m_RenderMode", "RenderMode"]).and_then(Val::as_i64);
                        if mode != Some(PARTICLE_MESH_RENDER_MODE) {
                            continue;
                        }
                        let Some(mesh) = field_any(&tree, &["m_Mesh", "Mesh"])
                            .and_then(Val::pptr)
                            .filter(|(_, path)| *path != 0)
                            .map(|(file, path)| PPtr {
                                file_id: file as i32,
                                path_id: path,
                            })
                            .and_then(|ptr| resolver.resolve(component.file_index, ptr).ok())
                        else {
                            continue;
                        };
                        let Some(info) = mesh_info(&mesh, &mut meshes) else {
                            continue;
                        };
                        stats.mesh_particle_polys +=
                            particles_of(resolver, scene, index) * f64::from(info.triangles);
                    }
                    _ => {}
                },
            }
        }
    }

    // The avatar's own skeleton, by bone name: `m_HumanDescription.m_Skeleton` has no pointers.
    if let Some(object) = avatar {
        if let Ok(avatar) = object.typed::<Avatar>() {
            for bone in &avatar.human_description.skeleton {
                if let Some(node) = nodes.iter().copied().find(|index| {
                    let node = &scene.nodes[*index];
                    node.name == bone.name
                        || node.anim_path.rsplit('/').next() == Some(bone.name.as_str())
                }) {
                    let node = &scene.nodes[node];
                    bones.insert((node.file_index, node.transform_id));
                }
            }
        }
    }
    stats.bones = bones.len() as f64;

    for bone in &physbones {
        let mut affected: BTreeSet<usize> = scene
            .descendants(bone.root)
            .into_iter()
            .filter(|index| nodes.contains(index))
            .collect();
        for ignored in &bone.ignored {
            for index in scene.descendants(*ignored) {
                affected.remove(&index);
            }
        }
        let colliders = collider_nodes
            .iter()
            .filter(|index| affected.contains(index))
            .count() as f64;
        stats.physbones_affected += affected.len() as f64;
        stats.physbones_checks += affected.len() as f64 * colliders;
    }

    for node_index in cloth_nodes {
        for component in &scene.nodes[node_index].components {
            if component.class_id != ids::SKINNED_MESH_RENDERER {
                continue;
            }
            let Some(object) = resolver.find(component.file_index, component.path_id) else {
                continue;
            };
            let Ok(renderer) = object.typed::<Renderer>() else {
                continue;
            };
            let Some(mesh) = renderer.mesh else {
                continue;
            };
            let Ok(mesh_object) = resolver.resolve(object.file_index, mesh) else {
                continue;
            };
            if let Some(info) = mesh_info(&mesh_object, &mut meshes) {
                stats.cloth_vertices += f64::from(info.vertices);
            }
        }
    }

    stats.constraint_depth = constraint_depth(&edges, &constrained) as f64;
    stats.forwarded_parameters =
        forwarded_parameters(written.iter().map(String::as_str)).len() as f64;
    stats.bounds = bounds.map(Bounds::size);
    stats.texture_mb = texture_megabytes(resolver, &materials);
    stats
}

/// The nodes a constraint component constrains: every pointer in its field tree that names a
/// Transform (Unity's `m_Sources`, VRChat's `Sources`, LookAt's `m_Target`, ...).
fn targets(
    resolver: &Resolver<'_>,
    scene: &Scene,
    from_file: usize,
    mono: &MonoBehaviour,
) -> Vec<usize> {
    let mut pointers = Vec::new();
    for (_, value) in mono.fields() {
        collect_ptrs(value, &mut pointers);
    }
    pointers
        .into_iter()
        .filter_map(|ptr| node_of(resolver, scene, from_file, ptr))
        .collect()
}

/// A PhysBone's root and the subtrees it ignores.
fn physbone(
    resolver: &Resolver<'_>,
    scene: &Scene,
    node: usize,
    from_file: usize,
    mono: &MonoBehaviour,
) -> PhysBone {
    let root = mono
        .field("rootTransform")
        .or_else(|| mono.field("m_RootTransform"))
        .and_then(Val::pptr)
        .filter(|(_, path)| *path != 0)
        .map(|(file, path)| PPtr {
            file_id: file as i32,
            path_id: path,
        })
        .and_then(|ptr| node_of(resolver, scene, from_file, ptr))
        .unwrap_or(node);
    let ignored = mono
        .field("ignoreTransforms")
        .or_else(|| mono.field("m_IgnoreTransforms"))
        .and_then(Val::as_arr)
        .into_iter()
        .flatten()
        .filter_map(Val::pptr)
        .filter(|(_, path)| *path != 0)
        .filter_map(|(file, path)| {
            node_of(
                resolver,
                scene,
                from_file,
                PPtr {
                    file_id: file as i32,
                    path_id: path,
                },
            )
        })
        .collect();
    PhysBone { root, ignored }
}

/// The summed `maxNumParticles` of the `ParticleSystem` components on `node`.
fn particles_of(resolver: &Resolver<'_>, scene: &Scene, node: usize) -> f64 {
    scene.nodes[node]
        .components
        .iter()
        .filter(|component| component.class_name == "ParticleSystem")
        .filter_map(|component| tree(resolver, component))
        .map(|tree| initial_max(&tree))
        .sum()
}

/// The texture memory: the bytes every texture a material of the avatar uses takes on the GPU,
/// each texture counted once. `m_CompleteImageSize` already covers the whole mip chain in the
/// format the bundle stores, so it is taken as is; a Crunch-compressed texture is stored smaller
/// than the surface it expands to, so its surface is computed instead.
fn texture_megabytes(resolver: &Resolver<'_>, materials: &BTreeSet<(usize, i64)>) -> f64 {
    let mut textures: BTreeSet<(usize, i64)> = BTreeSet::new();
    for (file_index, path_id) in materials {
        let Some(object) = resolver.find(*file_index, *path_id) else {
            continue;
        };
        let Ok(material) = object.typed::<Material>() else {
            continue;
        };
        for (_, env) in &material.saved.tex_envs {
            if let Ok(texture) = resolver.resolve(object.file_index, env.texture) {
                if texture.class_id() == ids::TEXTURE_2D {
                    textures.insert((texture.file_index, texture.path_id()));
                }
            }
        }
    }
    let bytes: f64 = textures
        .iter()
        .filter_map(|(file_index, path_id)| resolver.find(*file_index, *path_id))
        .filter_map(|object| object.typed::<Texture2D>().ok())
        .map(|texture| texture_bytes(&texture))
        .sum();
    bytes / (1024.0 * 1024.0)
}

/// The bytes one texture takes on the GPU.
fn texture_bytes(texture: &Texture2D) -> f64 {
    let pixels = f64::from(texture.width.max(0)) * f64::from(texture.height.max(0));
    // A mip chain adds a third of the base level (1/4 + 1/16 + ...).
    let mips = if texture.mip_count > 1 {
        4.0 / 3.0
    } else {
        1.0
    };
    // Crunch formats are stored compressed but expand to the surface below.
    let crunch = match texture.texture_format {
        28 | 30 => Some(0.5), // DXT1Crunched, ETC_RGB4Crunched
        29 | 31 => Some(1.0), // DXT5Crunched, ETC2_RGBA8Crunched
        _ => None,
    };
    if let Some(bytes_per_pixel) = crunch {
        return pixels * bytes_per_pixel * mips;
    }
    if texture.complete_image_size > 0 {
        return f64::from(texture.complete_image_size);
    }
    // Nothing stored: assume RGBA32, which is what an uncompressed texture would take.
    pixels * 4.0 * mips
}

/// The nodes of the avatar, and the `Avatar` object whose skeleton it names.
fn avatar_scope<'a>(
    resolver: &'a Resolver<'a>,
    scene: &Scene,
) -> Option<(BTreeSet<usize>, Object<'a>)> {
    // A bundle can hold more than one `Avatar` (a sub-avatar inside the prefab). VRChat ranks
    // everything in the file, so the outermost avatar with the most nodes is the one to count:
    // an avatar nested inside another is skipped, and a separate one loses to the larger.
    let mut candidates: Vec<(Object<'_>, usize, BTreeSet<usize>)> = resolver
        .of_class(ids::AVATAR)
        .into_iter()
        .filter_map(|avatar| {
            let root = animator_root(resolver, scene, avatar.path_id())?;
            let nodes: BTreeSet<usize> = scene.descendants(root).into_iter().collect();
            Some((avatar, root, nodes))
        })
        .collect();
    let chosen = outermost(
        &candidates
            .iter()
            .map(|(_, root, nodes)| (*root, nodes.clone()))
            .collect::<Vec<_>>(),
    )?;
    let index = candidates
        .iter()
        .position(|(_, root, nodes)| *root == chosen.0 && *nodes == chosen.1)?;
    let (avatar, _, nodes) = candidates.swap_remove(index);
    Some((nodes, avatar))
}

/// Pick the avatar to count out of `(root node, its nodes)` candidates: one nested inside another
/// is skipped, and of the rest the one with the most nodes wins (VRChat ranks the whole file).
fn outermost(candidates: &[(usize, BTreeSet<usize>)]) -> Option<(usize, BTreeSet<usize>)> {
    let mut best: Option<&(usize, BTreeSet<usize>)> = None;
    for (index, (root, nodes)) in candidates.iter().enumerate() {
        let nested = candidates
            .iter()
            .enumerate()
            .any(|(other, (other_root, other_nodes))| {
                other != index && other_root != root && other_nodes.contains(root)
            });
        if nested {
            continue;
        }
        if best.is_none_or(|(_, best_nodes)| nodes.len() > best_nodes.len()) {
            best = Some(&candidates[index]);
        }
    }
    best.cloned()
}

/// Walk the bundle and produce the numbers.
fn analyse(resolver: &Resolver<'_>, scene: &Scene) -> Analysis {
    match avatar_scope(resolver, scene) {
        Some((nodes, avatar)) => Analysis {
            scope: "avatar",
            stats: collect(resolver, scene, &nodes, Some(&avatar)),
        },
        None => Analysis {
            scope: "bundle",
            stats: collect(
                resolver,
                scene,
                &(0..scene.nodes.len()).collect::<BTreeSet<_>>(),
                None,
            ),
        },
    }
}

/// The `--json` document.
fn document(bundle: &str, analysis: &Analysis) -> Value {
    let mut stats = Map::new();
    for row in all_rows() {
        stats.insert(
            row.name.to_owned(),
            value_json(analysis.stats.measured(row.name)),
        );
    }
    let mut ranks = Map::new();
    let mut worst = Map::new();
    for platform in [Platform::Pc, Platform::Mobile] {
        let (rank, name) = overall(platform, &analysis.stats);
        ranks.insert(platform.key().to_owned(), json!(rank.name()));
        worst.insert(platform.key().to_owned(), json!(name));
    }
    let mut assumptions = Map::new();
    for (name, text) in ASSUMPTIONS {
        assumptions.insert(name.to_owned(), json!(text));
    }
    json!({
        "scope": analysis.scope,
        "bundle": bundle,
        "stats": Value::Object(stats),
        "estimated": ESTIMATED,
        "assumptions": Value::Object(assumptions),
        "ranks": Value::Object(ranks),
        "worst": Value::Object(worst),
        "limits": LIMITS,
        "unknownScripts": analysis.stats.unknown_scripts,
    })
}

/// `Medium (worst: Material Slots)`.
fn rank_summary(rank: Rank, worst: Option<&str>) -> String {
    match worst {
        Some(name) => format!("{} (worst: {name})", rank.name()),
        None => rank.name().to_owned(),
    }
}

/// The human-readable table.
fn text(bundle: &str, analysis: &Analysis) -> Lines {
    let stats = &analysis.stats;
    let (pc, pc_worst) = overall(Platform::Pc, stats);
    let (mobile, mobile_worst) = overall(Platform::Mobile, stats);
    let mut lines = Lines::new();
    lines.add(format_args!("# {bundle}  scope: {}", analysis.scope));
    lines.add(format_args!(
        "# PC {}, mobile {}",
        rank_summary(pc, pc_worst),
        rank_summary(mobile, mobile_worst)
    ));
    lines.add(format_args!(""));

    let rows = all_rows();
    let width = rows.iter().map(|row| row.name.len()).max().unwrap_or(0);
    for row in &rows {
        let value = stats.measured(row.name);
        match value {
            Some(value) => {
                let rank = row_for(Platform::Pc, row.name)
                    .map(|pc| rank_text(pc, &value))
                    .unwrap_or_default();
                let estimate = if ESTIMATED.contains(&row.name) {
                    " (estimated)"
                } else {
                    ""
                };
                lines.add(format_args!(
                    "{:<width$}  {:>12}  {rank}{estimate}",
                    row.name,
                    value_text(row.name, &value),
                    width = width
                ));
            }
            None => lines.add(format_args!(
                "{:<width$}  {:>12}  not readable from a bundle",
                row.name,
                "-",
                width = width
            )),
        }
    }

    lines.add(format_args!(""));
    lines.add(format_args!(
        "# estimated: PhysBones Collision Check Count (affected transforms x colliders under them),"
    ));
    lines.add(format_args!(
        "#           Forwarded Parameters (distinct parameter names the components write)"
    ));
    if stats.raycasts > RAYCAST_CAP {
        lines.add(format_args!(
            "Raycasts: {} VRCRaycast components (VRChat's hard cap is 80)",
            count_text(stats.raycasts)
        ));
    }
    if stats.unknown_scripts > 0 {
        lines.add(format_args!(
            "# {} MonoBehaviour(s) name no script: PhysBones, Contacts and Constraints may be missing",
            stats.unknown_scripts
        ));
    }

    let mut multiplying = Vec::new();
    if stats.physbones_components > 0.0 {
        multiplying.push(format!(
            "PhysBones: {} components x {} colliders -> {} collision checks (a collider counts only for the bones it is under)",
            count_text(stats.physbones_components),
            count_text(stats.physbones_colliders),
            count_text(stats.physbones_checks)
        ));
    }
    if stats.particle_systems > 0.0 {
        multiplying.push(format!(
            "Particles: {} systems, {} particles{}",
            count_text(stats.particle_systems),
            count_text(stats.particles_active),
            if stats.particle_collision {
                ", collision on (every particle is checked)"
            } else if stats.particle_trails {
                ", trails on"
            } else {
                ""
            }
        ));
    }
    if stats.material_slots > 4.0 {
        multiplying.push(format!(
            "Material Slots: {} (each is a draw call per mesh)",
            count_text(stats.material_slots)
        ));
    }
    if stats.bones > 75.0 {
        multiplying.push(format!(
            "Bones: {} (skinning cost follows the skeleton, not the meshes)",
            count_text(stats.bones)
        ));
    }
    if !multiplying.is_empty() {
        lines.add(format_args!(""));
        lines.add(format_args!("# what multiplies"));
        for line in multiplying {
            lines.add(format_args!("{line}"));
        }
    }
    lines
}

/// Run `vrchat-toolkit stats`.
pub fn run(src: &Source) -> Result<Payload> {
    let bundle = Bundle::from_bytes(&src.bytes)
        .with_context(|| format!("parsing bundle {}", src.label()))
        .input()?;
    let resolver = Resolver::new(&bundle);
    let scene = Scene::build(&resolver).input()?;
    let analysis = analyse(&resolver, &scene);
    let doc = document(src.label(), &analysis);
    let lines = text(src.label(), &analysis);
    Ok(Payload::new(doc, lines))
}

#[cfg(test)]
mod tests {
    use super::*;
    use unity_asset_model::fields::Model;

    /// The rank a PC stat alone gives.
    fn pc(name: &str, value: Measured) -> Rank {
        rank_of(&row_for(Platform::Pc, name).unwrap().limits, &value)
    }

    /// The rank a mobile stat alone gives.
    fn mobile(name: &str, value: Measured) -> Rank {
        rank_of(&row_for(Platform::Mobile, name).unwrap().limits, &value)
    }

    #[test]
    fn the_table_is_read_verbatim() {
        assert_eq!(
            row_for(Platform::Pc, "Triangles").unwrap().limits,
            Limits::Count([32000.0, 70000.0, 70000.0, 70000.0])
        );
        assert_eq!(
            row_for(Platform::Mobile, "Triangles").unwrap().limits,
            Limits::Count([7500.0, 10000.0, 15000.0, 20000.0])
        );
        assert_eq!(
            row_for(Platform::Pc, "Particle Trails Enabled")
                .unwrap()
                .limits,
            Limits::Flag([false, false, true, true])
        );
        assert_eq!(
            row_for(Platform::Mobile, "Particle Trails Enabled")
                .unwrap()
                .limits,
            Limits::Flag([false, false, false, true])
        );
        assert_eq!(
            row_for(Platform::Pc, "Bounds Size").unwrap().limits,
            Limits::Size([
                [2.5, 2.5, 2.5],
                [4.0, 4.0, 4.0],
                [5.0, 6.0, 5.0],
                [5.0, 6.0, 5.0],
            ])
        );
        assert_eq!(PC.len(), 31);
        assert_eq!(MOBILE.len(), 25);
        assert_eq!(all_rows().len(), 31);
    }

    #[test]
    fn every_row_climbs_from_excellent_to_poor() {
        for row in PC.iter().chain(MOBILE) {
            match row.limits {
                Limits::Count(limits) => {
                    for pair in limits.windows(2) {
                        assert!(
                            pair[0] <= pair[1],
                            "{} is not monotonic: {limits:?}",
                            row.name
                        );
                    }
                }
                Limits::Size(limits) => {
                    for axis in 0..3 {
                        for pair in limits.windows(2) {
                            assert!(
                                pair[0][axis] <= pair[1][axis],
                                "{} is not monotonic on axis {axis}: {limits:?}",
                                row.name
                            );
                        }
                    }
                }
                Limits::Flag(limits) => {
                    for pair in limits.windows(2) {
                        assert!(!pair[0] || pair[1], "{} is not monotonic", row.name);
                    }
                }
            }
        }
    }

    #[test]
    fn a_limit_is_inclusive_and_one_more_crosses_it() {
        for row in PC.iter().chain(MOBILE) {
            for index in 0..4 {
                let at = match row.limits {
                    Limits::Count(limits) => Measured::Count(limits[index]),
                    Limits::Size(limits) => Measured::Size(limits[index]),
                    Limits::Flag(limits) => Measured::Flag(limits[index]),
                };
                // At the limit: that rank, or a better one the row repeats.
                assert!(
                    rank_of(&row.limits, &at) <= Rank::from_index(index),
                    "{} at limit {index}",
                    row.name
                );
                // Just above: never better than the column it left.
                let above = match row.limits {
                    Limits::Count(limits) => Measured::Count(limits[index] + 1.0),
                    Limits::Size(limits) => {
                        Measured::Size([limits[index][0], limits[index][1], limits[index][2] + 1.0])
                    }
                    Limits::Flag(limits) => Measured::Flag(!limits[index]),
                };
                if matches!(row.limits, Limits::Flag(_)) {
                    continue;
                }
                assert!(
                    rank_of(&row.limits, &above) >= Rank::from_index(index),
                    "{} above limit {index}",
                    row.name
                );
            }
            if let Limits::Count(limits) = row.limits {
                assert_eq!(
                    rank_of(&row.limits, &Measured::Count(limits[3] + 1.0)),
                    Rank::VeryPoor,
                    "{} above Poor",
                    row.name
                );
            }
        }
    }

    #[test]
    fn material_slots_walk_the_pc_ranks() {
        assert_eq!(pc("Material Slots", Measured::Count(0.0)), Rank::Excellent);
        assert_eq!(pc("Material Slots", Measured::Count(4.0)), Rank::Excellent);
        assert_eq!(pc("Material Slots", Measured::Count(5.0)), Rank::Good);
        assert_eq!(pc("Material Slots", Measured::Count(8.0)), Rank::Good);
        assert_eq!(pc("Material Slots", Measured::Count(9.0)), Rank::Medium);
        assert_eq!(pc("Material Slots", Measured::Count(16.0)), Rank::Medium);
        assert_eq!(pc("Material Slots", Measured::Count(17.0)), Rank::Poor);
        assert_eq!(pc("Material Slots", Measured::Count(32.0)), Rank::Poor);
        assert_eq!(pc("Material Slots", Measured::Count(33.0)), Rank::VeryPoor);
    }

    #[test]
    fn triangles_walk_both_tables() {
        assert_eq!(pc("Triangles", Measured::Count(32000.0)), Rank::Excellent);
        assert_eq!(pc("Triangles", Measured::Count(32001.0)), Rank::Good);
        assert_eq!(pc("Triangles", Measured::Count(70000.0)), Rank::Good);
        assert_eq!(pc("Triangles", Measured::Count(70001.0)), Rank::VeryPoor);
        assert_eq!(
            mobile("Triangles", Measured::Count(7500.0)),
            Rank::Excellent
        );
        assert_eq!(mobile("Triangles", Measured::Count(20000.0)), Rank::Poor);
        assert_eq!(
            mobile("Triangles", Measured::Count(20001.0)),
            Rank::VeryPoor
        );
    }

    #[test]
    fn bones_follow_the_mobile_table() {
        assert_eq!(mobile("Bones", Measured::Count(75.0)), Rank::Excellent);
        assert_eq!(mobile("Bones", Measured::Count(76.0)), Rank::Good);
        assert_eq!(mobile("Bones", Measured::Count(90.0)), Rank::Good);
        assert_eq!(mobile("Bones", Measured::Count(150.0)), Rank::Medium);
        assert_eq!(mobile("Bones", Measured::Count(151.0)), Rank::VeryPoor);
    }

    #[test]
    fn a_switch_at_false_is_excellent() {
        assert_eq!(
            pc("Particle Trails Enabled", Measured::Flag(false)),
            Rank::Excellent
        );
        assert_eq!(
            pc("Particle Trails Enabled", Measured::Flag(true)),
            Rank::Medium
        );
        assert_eq!(
            mobile("Particle Trails Enabled", Measured::Flag(true)),
            Rank::Poor
        );
        assert_eq!(
            pc("Particle Collision Enabled", Measured::Flag(false)),
            Rank::Excellent
        );
    }

    #[test]
    fn bounds_are_compared_axis_by_axis() {
        assert_eq!(
            pc("Bounds Size", Measured::Size([2.5, 2.5, 2.5])),
            Rank::Excellent
        );
        assert_eq!(
            pc("Bounds Size", Measured::Size([3.0, 3.0, 3.0])),
            Rank::Good
        );
        assert_eq!(
            pc("Bounds Size", Measured::Size([5.0, 6.0, 5.0])),
            Rank::Medium
        );
        // One axis past the Poor box is enough.
        assert_eq!(
            pc("Bounds Size", Measured::Size([5.1, 6.0, 5.0])),
            Rank::VeryPoor
        );
    }

    #[test]
    fn the_overall_rank_is_the_worst_stat() {
        let stats = Stats {
            triangles: 100.0,
            material_slots: 10.0,
            ..Stats::default()
        };
        assert_eq!(
            overall(Platform::Pc, &stats),
            (Rank::Medium, Some("Material Slots"))
        );
        let stats = Stats {
            triangles: 1.0,
            material_slots: 40.0,
            ..Stats::default()
        };
        assert_eq!(
            overall(Platform::Pc, &stats),
            (Rank::VeryPoor, Some("Material Slots"))
        );
        assert_eq!(
            overall(Platform::Mobile, &stats),
            (Rank::VeryPoor, Some("Material Slots"))
        );
        let empty = Stats::default();
        assert_eq!(overall(Platform::Pc, &empty), (Rank::Excellent, None));
    }

    #[test]
    fn bounds_size_comes_from_the_world_matrix() {
        let world = Mat4::from_trs(
            Vec3::new(1.0, 0.0, 0.0),
            unity_asset_model::math::Quat::IDENTITY,
            Vec3::ONE,
        );
        let mut bounds = Bounds {
            min: Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY),
            max: Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY),
        };
        bounds.grow(&world, Vec3::ZERO, Vec3::new(1.0, 2.0, 3.0));
        let size = bounds.size();
        assert!((size[0] - 2.0).abs() < 1e-6);
        assert!((size[1] - 4.0).abs() < 1e-6);
        assert!((size[2] - 6.0).abs() < 1e-6);
        let other = Bounds {
            min: Vec3::new(5.0, 0.0, 0.0),
            max: Vec3::new(6.0, 1.0, 1.0),
        };
        let merged = bounds.union(other);
        assert!((merged.size()[0] - 6.0).abs() < 1e-6);
        assert!((merged.size()[1] - 4.0).abs() < 1e-6);
    }

    #[test]
    fn constraint_depth_is_the_longest_chain() {
        let constrained: BTreeSet<usize> = [1, 2, 3].into_iter().collect();
        let mut edges: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        edges.insert(1, vec![2]);
        edges.insert(2, vec![3]);
        edges.insert(3, vec![]);
        assert_eq!(constraint_depth(&edges, &constrained), 3);

        // A constraint onto something unconstrained adds nothing to the chain.
        let mut edges: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        edges.insert(1, vec![2, 9]);
        edges.insert(2, vec![]);
        assert_eq!(constraint_depth(&edges, &constrained), 2);

        // A cycle is cut, not followed for ever.
        let mut edges: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        edges.insert(1, vec![2]);
        edges.insert(2, vec![1]);
        assert!(constraint_depth(&edges, &constrained) <= 3);
    }

    #[test]
    fn the_tables_cover_every_stat_or_say_it_is_unreadable() {
        let stats = Stats {
            bounds: Some([0.0, 0.0, 0.0]),
            ..Stats::default()
        };
        for row in all_rows() {
            assert_eq!(
                stats.measured(row.name).is_some(),
                !UNREADABLE.contains(&row.name),
                "{}",
                row.name
            );
        }
        for name in UNREADABLE {
            assert!(
                row_for(Platform::Pc, name).is_some() || row_for(Platform::Mobile, name).is_some()
            );
        }
    }

    #[test]
    fn text_helpers_are_stable() {
        assert_eq!(count_text(12.0), "12");
        assert_eq!(count_text(12.5), "12.5");
        assert_eq!(box_text(&[1.0, 2.0, 3.0]), "1.00x2.00x3.00");
        assert_eq!(flag_text(true), "True");
        let row = row_for(Platform::Pc, "Material Slots").unwrap();
        assert_eq!(
            rank_text(row, &Measured::Count(12.0)),
            "-> Medium (Poor limit 32)"
        );
        assert_eq!(
            rank_text(row, &Measured::Count(4.0)),
            "-> Excellent (Good limit 8)"
        );
        assert_eq!(
            rank_text(row, &Measured::Count(64.0)),
            "-> Very Poor (Poor limit 32)"
        );
        assert_eq!(
            value_text("Texture Memory", &Measured::Count(18.5)),
            "18.5 MB"
        );
        assert_eq!(value_text("Bones", &Measured::Count(75.0)), "75");
        assert_eq!(
            value_text("Bounds Size", &Measured::Size([1.0, 2.0, 3.0])),
            "1.00x2.00x3.00 m"
        );
    }

    #[test]
    fn the_text_output_carries_the_ranks_and_the_gaps() {
        let analysis = Analysis {
            scope: "avatar",
            stats: Stats {
                triangles: 40000.0,
                bounds: Some([1.5, 1.8, 0.9]),
                material_slots: 12.0,
                physbones_components: 2.0,
                physbones_colliders: 3.0,
                physbones_affected: 10.0,
                physbones_checks: 30.0,
                ..Stats::default()
            },
        };
        let text = text("b.vrca", &analysis).into_string();
        assert!(text.contains("# b.vrca  scope: avatar"), "{text}");
        assert!(
            text.contains("PC Medium (worst: Material Slots), mobile Very Poor (worst: Triangles)"),
            "{text}"
        );
        assert!(
            text.contains("40000  -> Good (Medium limit 70000)"),
            "{text}"
        );
        assert!(text.contains("12  -> Medium (Poor limit 32)"), "{text}");
        assert!(text.contains("-> Excellent (False)"), "{text}");
        assert!(text.contains("not readable from a bundle"), "{text}");
        assert!(text.contains("Texture Memory"), "{text}");
        assert!(text.contains("# what multiplies"), "{text}");
        assert!(
            text.contains("PhysBones: 2 components x 3 colliders"),
            "{text}"
        );
    }

    #[test]
    fn a_raycast_counts_by_its_resolved_class_name() {
        assert_eq!(script_kind("VRCRaycast"), Script::Raycast);
        assert_eq!(script_kind("VRCPhysBone"), Script::PhysBone);
        assert_eq!(script_kind("VRCPhysBoneCollider"), Script::PhysBoneCollider);
        assert_eq!(script_kind("VRCContactSender"), Script::Contact);
        assert_eq!(script_kind("VRCContactReceiver"), Script::Contact);
        assert_eq!(script_kind("ParentConstraint"), Script::Constraint);
        assert_eq!(script_kind("VRCParentConstraint"), Script::Constraint);
        // A class that merely mentions a raycast is not one.
        assert_eq!(script_kind("RaycastSensor"), Script::Other);
        assert_eq!(script_kind("VRCRaycastHelper"), Script::Other);
    }

    #[test]
    fn forwarded_parameters_are_trimmed_unique_and_non_empty() {
        let found =
            forwarded_parameters([" Ahoge ", "", "   ", "Ahoge", "Nade_Hand", "Nade_Hand "]);
        assert_eq!(
            found.iter().map(String::as_str).collect::<Vec<_>>(),
            ["Ahoge", "Nade_Hand"]
        );
        assert!(forwarded_parameters(["", "\t"]).is_empty());
        assert_eq!(forwarded_parameters(Vec::new()).len(), 0);
        // The count is the size of that set, not the number of components.
        let stats = Stats {
            forwarded_parameters: forwarded_parameters(["A", " A", "B"]).len() as f64,
            ..Stats::default()
        };
        assert_eq!(
            stats.measured("Forwarded Parameters"),
            Some(Measured::Count(2.0))
        );
    }

    #[test]
    fn every_assumption_names_a_stat_and_says_why() {
        for (name, text) in ASSUMPTIONS {
            assert!(
                row_for(Platform::Pc, name).is_some() || row_for(Platform::Mobile, name).is_some(),
                "{name} is not a row of either table"
            );
            assert!(!text.trim().is_empty(), "{name} has no assumption text");
        }
        let doc = document(
            "b.vrca",
            &Analysis {
                scope: "avatar",
                stats: Stats::default(),
            },
        );
        for (name, text) in ASSUMPTIONS {
            assert_eq!(doc["assumptions"][name], text);
        }
    }

    /// A `Texture2D` with only the fields the texture memory looks at.
    fn texture(width: i32, height: i32, size: u32, format: i32, mips: i32) -> Texture2D {
        let value = Val::Obj(vec![
            ("m_Name".to_owned(), Val::Str("t".into())),
            ("m_Width".to_owned(), Val::Int(i64::from(width))),
            ("m_Height".to_owned(), Val::Int(i64::from(height))),
            ("m_CompleteImageSize".to_owned(), Val::Int(i64::from(size))),
            ("m_TextureFormat".to_owned(), Val::Int(i64::from(format))),
            ("m_MipCount".to_owned(), Val::Int(i64::from(mips))),
            ("m_IsReadable".to_owned(), Val::Bool(false)),
            ("m_ImageCount".to_owned(), Val::Int(1)),
            ("m_TextureDimension".to_owned(), Val::Int(2)),
            (
                "m_StreamData".to_owned(),
                Val::Obj(vec![
                    ("offset".to_owned(), Val::UInt(0)),
                    ("size".to_owned(), Val::UInt(0)),
                    ("path".to_owned(), Val::Str(String::new())),
                ]),
            ),
            ("image data".to_owned(), Val::Typeless(Vec::new())),
        ]);
        <Texture2D as Model>::from_val(&value).unwrap()
    }

    #[test]
    fn texture_memory_is_the_stored_surface_with_its_mips() {
        // 1024x1024 DXT1 with a full mip chain: 512 KiB plus a third more.
        let stored = texture(1024, 1024, 699_064, 10, 11);
        assert!((texture_bytes(&stored) - 699_064.0).abs() < 1.0);
        // Crunch stores less than the DXT surface it expands to.
        let crunched = texture(1024, 1024, 12_000, 28, 11);
        let expected = 1024.0 * 1024.0 * 0.5 * (4.0 / 3.0);
        assert!((texture_bytes(&crunched) - expected).abs() < 1.0);
        // Nothing stored and no mip chain: RGBA32 of the base level.
        let bare = texture(1024, 1024, 0, 3, 1);
        assert!((texture_bytes(&bare) - 1024.0 * 1024.0 * 4.0).abs() < 1.0);
    }

    #[test]
    fn the_outermost_avatar_with_the_most_nodes_is_counted() {
        let nodes = |ids: &[usize]| ids.iter().copied().collect::<BTreeSet<_>>();
        // 2 sits inside 1: the outer one wins even though it is listed second.
        let nested = vec![(2, nodes(&[2, 3])), (1, nodes(&[1, 2, 3, 4]))];
        assert_eq!(outermost(&nested).map(|(root, _)| root), Some(1));
        // Two separate avatars: the larger wins.
        let apart = vec![(1, nodes(&[1])), (5, nodes(&[5, 6, 7]))];
        assert_eq!(outermost(&apart).map(|(root, _)| root), Some(5));
        // A single avatar is itself.
        assert_eq!(
            outermost(&[(9, nodes(&[9, 10]))]).map(|(root, _)| root),
            Some(9)
        );
        assert!(outermost(&[]).is_none());
    }

    #[test]
    fn a_capped_raycast_count_warns_in_the_text() {
        let at_cap = Stats {
            bounds: Some([1.0, 1.0, 1.0]),
            raycasts: RAYCAST_CAP,
            ..Stats::default()
        };
        let text_at_cap = text(
            "b.vrca",
            &Analysis {
                scope: "avatar",
                stats: at_cap,
            },
        )
        .into_string();
        assert!(!text_at_cap.contains("hard cap"), "{text_at_cap}");

        let over = text(
            "b.vrca",
            &Analysis {
                scope: "avatar",
                stats: Stats {
                    bounds: Some([1.0, 1.0, 1.0]),
                    raycasts: RAYCAST_CAP + 1.0,
                    ..Stats::default()
                },
            },
        )
        .into_string();
        assert!(
            over.contains("Raycasts: 81 VRCRaycast components (VRChat's hard cap is 80)"),
            "{over}"
        );
        // It still ranks on the published row.
        assert_eq!(pc("Raycasts", Measured::Count(81.0)), Rank::VeryPoor);
        assert_eq!(pc("Raycasts", Measured::Count(15.0)), Rank::Poor);
        assert_eq!(mobile("Raycasts", Measured::Count(8.0)), Rank::Poor);
    }

    #[test]
    fn the_document_keeps_the_published_shape() {
        let analysis = Analysis {
            scope: "avatar",
            stats: Stats::default(),
        };
        let doc = document("b.vrca", &analysis);
        assert_eq!(doc["scope"], "avatar");
        assert_eq!(doc["bundle"], "b.vrca");
        assert_eq!(doc["limits"], LIMITS);
        assert_eq!(doc["estimated"][0], "PhysBones Collision Check Count");
        assert!(doc["estimated"]
            .as_array()
            .unwrap()
            .iter()
            .any(|name| name == "Forwarded Parameters"));
        assert_eq!(doc["ranks"]["pc"], "Excellent");
        assert_eq!(doc["stats"]["Raycasts"], 0);
        assert_eq!(doc["stats"]["Forwarded Parameters"], 0);
        assert!(doc["stats"]["Face Tracking Operations"].is_null());
        assert_eq!(doc["stats"]["Triangles"], 0);
        assert!(doc["worst"]["pc"].is_null());
    }
}
