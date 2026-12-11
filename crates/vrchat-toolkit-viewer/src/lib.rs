//! Pure-Rust 3D `.vrca` avatar previewer: Unity bundle geometry extractor, software Z-buffer
//! rasterizer, PNG snapshot renderer, and interactive `egui` viewport/standalone window.

use anyhow::Result;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::f32::consts::PI;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use unity_asset_io::serialized::SerializedFile;
use unity_asset_io::value::Val;
use unity_asset_io::Bundle;

// ---------------------------------------------------------------------------------------------------------------
// Reading a `Val`
//
// These keep the widening and the "nothing sensible" answers this renderer was written against, so the numbers
// it computes (and therefore the pixels) do not move now that `unity-asset-io` holds the value tree.

/// The text of a string value.
fn text_of(value: &Val) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// A number as `i64`: an unsigned one only when it fits, a `bool` as 0 or 1.
fn as_i64(value: &Val) -> Option<i64> {
    match value {
        Val::Int(i) => Some(*i),
        Val::UInt(u) => i64::try_from(*u).ok(),
        Val::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// A number as `f64`: a single-precision float widened exactly, an integer widened.
fn as_f64(value: &Val) -> Option<f64> {
    match value {
        Val::F32(f) => Some(f64::from(*f)),
        Val::F64(f) => Some(*f),
        other => as_i64(other).map(|i| i as f64),
    }
}

/// The path ID of a `PPtr` (its `m_PathID`).
fn pptr_path_id(value: &Val) -> Option<i64> {
    value.get("m_PathID").and_then(as_i64)
}

const CLASS_GAME_OBJECT: i32 = 1;
const CLASS_TRANSFORM: i32 = 4;
const CLASS_MATERIAL: i32 = 21;
const CLASS_MESH_RENDERER: i32 = 23;
const CLASS_MESH_FILTER: i32 = 33;
const CLASS_MESH: i32 = 43;
const CLASS_SKINNED_MESH_RENDERER: i32 = 137;
const CLASS_RECT_TRANSFORM: i32 = 224;

const DEFAULT_MAT_COLOR: [f32; 3] = [0.78, 0.79, 0.83];
const MAX_RENDER_DIM: usize = 960;
const MIN_RENDER_DIM: usize = 64;

// ---------------------------------------------------------------------------------------------------------------
// Math primitives (Unity left-handed coordinate system: +X left of viewer, +Y up, +Z avatar front)

#[inline]
fn v3_add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
fn v3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn v3_scale(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
fn v3_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn v3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn v3_len_sq(a: [f32; 3]) -> f32 {
    v3_dot(a, a)
}

#[inline]
fn v3_normalize(a: [f32; 3]) -> [f32; 3] {
    let len_sq = v3_len_sq(a);
    if len_sq > 1e-12 && len_sq.is_finite() {
        let inv = len_sq.sqrt().recip();
        [a[0] * inv, a[1] * inv, a[2] * inv]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn v3_lerp(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

#[inline]
fn finite_or_zero(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Column-major 4x4 matrix (`m[col][row]`), matching Unity's `Matrix4x4` column-vector convention.
#[derive(Debug, Clone, Copy)]
struct Mat4([[f32; 4]; 4]);

impl Mat4 {
    const IDENTITY: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]);

    /// Builds `T * R * S` from Unity local position, quaternion `(x, y, z, w)`, and scale.
    fn from_trs(pos: [f32; 3], rot: [f32; 4], scale: [f32; 3]) -> Self {
        let q_len_sq = rot[0] * rot[0] + rot[1] * rot[1] + rot[2] * rot[2] + rot[3] * rot[3];
        let (x, y, z, w) = if q_len_sq > 1e-12 && q_len_sq.is_finite() {
            let inv = q_len_sq.sqrt().recip();
            (rot[0] * inv, rot[1] * inv, rot[2] * inv, rot[3] * inv)
        } else {
            (0.0, 0.0, 0.0, 1.0)
        };

        let xx = x * x;
        let yy = y * y;
        let zz = z * z;
        let xy = x * y;
        let xz = x * z;
        let yz = y * z;
        let wx = w * x;
        let wy = w * y;
        let wz = w * z;

        let [sx, sy, sz] = scale;
        Self([
            [
                (1.0 - 2.0 * (yy + zz)) * sx,
                (2.0 * (xy + wz)) * sx,
                (2.0 * (xz - wy)) * sx,
                0.0,
            ],
            [
                (2.0 * (xy - wz)) * sy,
                (1.0 - 2.0 * (xx + zz)) * sy,
                (2.0 * (yz + wx)) * sy,
                0.0,
            ],
            [
                (2.0 * (xz + wy)) * sz,
                (2.0 * (yz - wx)) * sz,
                (1.0 - 2.0 * (xx + yy)) * sz,
                0.0,
            ],
            [pos[0], pos[1], pos[2], 1.0],
        ])
    }

    fn mul(&self, rhs: &Self) -> Self {
        let a = &self.0;
        let b = &rhs.0;
        let mut out = [[0.0f32; 4]; 4];
        for col in 0..4 {
            for row in 0..4 {
                out[col][row] = a[0][row] * b[col][0]
                    + a[1][row] * b[col][1]
                    + a[2][row] * b[col][2]
                    + a[3][row] * b[col][3];
            }
        }
        Self(out)
    }

    #[inline]
    fn transform_point(&self, p: [f32; 3]) -> [f32; 3] {
        let m = &self.0;
        [
            m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
            m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
            m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
        ]
    }

    #[inline]
    fn transform_vec3(&self, v: [f32; 3]) -> [f32; 3] {
        let m = &self.0;
        [
            m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2],
            m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2],
            m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2],
        ]
    }

    fn det3(&self) -> f32 {
        let m = &self.0;
        let c00 = m[1][1] * m[2][2] - m[2][1] * m[1][2];
        let c01 = m[1][0] * m[2][2] - m[2][0] * m[1][2];
        let c02 = m[1][0] * m[2][1] - m[2][0] * m[1][1];
        m[0][0] * c00 - m[0][1] * c01 + m[0][2] * c02
    }

    /// Inverse-transpose of the upper-left 3x3 (column-major), falling back to the upper 3x3 if singular.
    fn normal_matrix(&self) -> [[f32; 3]; 3] {
        let m = &self.0;
        let det = self.det3();
        if det.abs() < 1e-10 || !det.is_finite() {
            return [
                [m[0][0], m[0][1], m[0][2]],
                [m[1][0], m[1][1], m[1][2]],
                [m[2][0], m[2][1], m[2][2]],
            ];
        }
        let inv_det = det.recip();
        // Cofactor matrix divided by det is directly (M^-1)^T.
        [
            [
                (m[1][1] * m[2][2] - m[2][1] * m[1][2]) * inv_det,
                -(m[1][0] * m[2][2] - m[2][0] * m[1][2]) * inv_det,
                (m[1][0] * m[2][1] - m[2][0] * m[1][1]) * inv_det,
            ],
            [
                -(m[0][1] * m[2][2] - m[2][1] * m[0][2]) * inv_det,
                (m[0][0] * m[2][2] - m[2][0] * m[0][2]) * inv_det,
                -(m[0][0] * m[2][1] - m[2][0] * m[0][1]) * inv_det,
            ],
            [
                (m[0][1] * m[1][2] - m[1][1] * m[0][2]) * inv_det,
                -(m[0][0] * m[1][2] - m[1][0] * m[0][2]) * inv_det,
                (m[0][0] * m[1][1] - m[1][0] * m[0][1]) * inv_det,
            ],
        ]
    }
}

#[inline]
fn transform_normal3(nm: &[[f32; 3]; 3], n: [f32; 3]) -> [f32; 3] {
    [
        nm[0][0] * n[0] + nm[1][0] * n[1] + nm[2][0] * n[2],
        nm[0][1] * n[0] + nm[1][1] * n[1] + nm[2][1] * n[2],
        nm[0][2] * n[0] + nm[1][2] * n[1] + nm[2][2] * n[2],
    ]
}

/// Decodes an IEEE 754 binary16 (half-precision float) into `f32`.
pub fn f16_to_f32(bits: u16) -> f32 {
    let sign = u32::from(bits >> 15) << 31;
    let exp = u32::from((bits >> 10) & 0x1f);
    let frac = u32::from(bits & 0x03ff);

    if exp == 0 {
        if frac == 0 {
            return f32::from_bits(sign);
        }
        // Subnormal: normalize by shifting fraction until implicit leading bit (bit 10) is set.
        let mut f = frac;
        let mut e: i32 = -14;
        while (f & 0x0400) == 0 {
            f <<= 1;
            e -= 1;
        }
        f &= 0x03ff;
        let exp32 = (e + 127) as u32;
        f32::from_bits(sign | (exp32 << 23) | (f << 13))
    } else if exp == 31 {
        // Infinity (frac == 0) or NaN (frac != 0).
        f32::from_bits(sign | (0xff << 23) | (frac << 13))
    } else {
        let exp32 = exp + (127 - 15);
        f32::from_bits(sign | (exp32 << 23) | (frac << 13))
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Scene representation and Unity bundle extraction

/// One renderable mesh/submesh batch already transformed into world space.
#[derive(Debug, Clone)]
pub struct RenderSubMesh {
    #[allow(dead_code)]
    pub name: String,
    pub active: bool,
    pub color: [f32; 3],
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub colors: Option<Vec<[f32; 3]>>,
    pub triangles: Vec<[u32; 3]>,
}

/// Extracted 3D avatar scene ready for software rasterization.
#[derive(Debug, Clone)]
pub struct Scene {
    pub label: String,
    pub unity_version: String,
    pub mesh_count: usize,
    pub active_mesh_count: usize,
    pub vertex_count: usize,
    pub triangle_count: usize,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub submeshes: Vec<RenderSubMesh>,
}

/// Loads and extracts a 3D scene from a `.vrca` bundle on disk.
pub fn load_scene_from_path(path: &Path) -> Result<Scene> {
    let bytes = std::fs::read(path)
        .map_err(|e| anyhow::anyhow!("cannot read bundle {}: {}", path.display(), e))?;
    let label = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    load_scene_from_bytes(&bytes, &label)
}

/// Loads and extracts a 3D scene from raw UnityFS bundle bytes.
pub fn load_scene_from_bytes(bytes: &[u8], label: &str) -> Result<Scene> {
    let bundle = Bundle::from_bytes(bytes)?;
    let unity_version = {
        let rev = bundle.header().unity_revision.trim();
        if !rev.is_empty() {
            rev.to_string()
        } else {
            bundle.header().unity_version.trim().to_string()
        }
    };

    // Index all bundle nodes (especially `.resS`) by full path, basename, and lowercase forms.
    let mut resources: HashMap<String, Vec<u8>> = HashMap::new();
    for node in bundle.nodes() {
        if let Some(data) = bundle.node_bytes(node) {
            if !data.is_empty() {
                let bytes_vec = data.to_vec();
                resources.insert(node.path.clone(), bytes_vec.clone());
                resources.insert(node.path.to_ascii_lowercase(), bytes_vec.clone());
                let base = path_basename(&node.path);
                resources
                    .entry(base.to_string())
                    .or_insert_with(|| bytes_vec.clone());
                resources
                    .entry(base.to_ascii_lowercase())
                    .or_insert(bytes_vec);
            }
        }
    }

    // Every SerializedFile the bundle holds, in directory order (`unity-asset-io` parses them on open).
    let files = bundle.files();

    let mut submeshes = Vec::new();
    let mut mesh_count = 0usize;
    let mut active_mesh_count = 0usize;
    let mut any_type_trees = false;

    for sf in files {
        if sf.has_type_trees() {
            any_type_trees = true;
        }
        extract_serialized_file(
            sf,
            &resources,
            &mut submeshes,
            &mut mesh_count,
            &mut active_mesh_count,
        );
    }

    if !any_type_trees {
        anyhow::bail!("this bundle carries no type trees: its meshes cannot be read");
    }

    let vertex_count: usize = submeshes.iter().map(|s| s.positions.len()).sum();
    let triangle_count: usize = submeshes.iter().map(|s| s.triangles.len()).sum();
    let (aabb_min, aabb_max) = compute_scene_aabb(&submeshes);

    Ok(Scene {
        label: label.to_string(),
        unity_version,
        mesh_count,
        active_mesh_count,
        vertex_count,
        triangle_count,
        aabb_min,
        aabb_max,
        submeshes,
    })
}

fn path_basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn lookup_resource<'a>(resources: &'a HashMap<String, Vec<u8>>, path: &str) -> Option<&'a [u8]> {
    if path.is_empty() {
        return None;
    }
    let trimmed = path.trim();
    if let Some(b) = resources.get(trimmed) {
        return Some(b.as_slice());
    }
    let stripped = trimmed.strip_prefix("archive:/").unwrap_or(trimmed);
    if let Some(b) = resources.get(stripped) {
        return Some(b.as_slice());
    }
    let base = path_basename(stripped);
    if let Some(b) = resources.get(base) {
        return Some(b.as_slice());
    }
    resources.get(&base.to_ascii_lowercase()).map(Vec::as_slice)
}

struct GameObjectData {
    name: String,
    active: bool,
}

struct TransformData {
    game_object: i64,
    father: i64,
    local: Mat4,
}

struct SubMeshRange {
    first_byte: usize,
    index_count: usize,
    topology: i32,
    base_vertex: u32,
}

struct ParsedMesh {
    name: String,
    positions: Vec<[f32; 3]>,
    normals: Option<Vec<[f32; 3]>>,
    colors: Option<Vec<[f32; 3]>>,
    bone_weights: Option<Vec<[f32; 4]>>,
    bone_indices: Option<Vec<[u32; 4]>>,
    bind_poses: Vec<Mat4>,
    submeshes: Vec<Vec<[u32; 3]>>,
}

struct MeshRendererData {
    game_object: i64,
    enabled: bool,
    materials: Vec<i64>,
}

struct SkinnedRendererData {
    game_object: i64,
    enabled: bool,
    mesh: i64,
    materials: Vec<i64>,
    bones: Vec<i64>,
    root_bone: i64,
}

/// Whether the file's raw buffers (a mesh's vertex data, its index buffer) are little-endian.
///
/// The type tree does not carry the endianness and `unity-asset-io` does not expose it, so read the header:
/// byte 16 is the endianness marker, always written little-endian, and 0 means a little-endian file.
fn file_is_little_endian(sf: &SerializedFile) -> bool {
    match sf.raw().get(16..20) {
        Some(marker) => u32::from_le_bytes([marker[0], marker[1], marker[2], marker[3]]) == 0,
        None => true,
    }
}

fn extract_serialized_file(
    sf: &SerializedFile,
    resources: &HashMap<String, Vec<u8>>,
    out_submeshes: &mut Vec<RenderSubMesh>,
    out_mesh_count: &mut usize,
    out_active_mesh_count: &mut usize,
) {
    let mut game_objects: HashMap<i64, GameObjectData> = HashMap::new();
    let mut transforms: HashMap<i64, TransformData> = HashMap::new();
    let mut go_to_transform: HashMap<i64, i64> = HashMap::new();
    let mut materials: HashMap<i64, [f32; 3]> = HashMap::new();
    let mut meshes: HashMap<i64, ParsedMesh> = HashMap::new();
    let mut mesh_filters: HashMap<i64, i64> = HashMap::new();
    let mut mesh_renderers: Vec<MeshRendererData> = Vec::new();
    let mut skinned_renderers: Vec<SkinnedRendererData> = Vec::new();

    let little = file_is_little_endian(sf);

    for object in sf.objects() {
        let class_id = object.class_id;
        match class_id {
            CLASS_GAME_OBJECT
            | CLASS_TRANSFORM
            | CLASS_RECT_TRANSFORM
            | CLASS_MATERIAL
            | CLASS_MESH
            | CLASS_MESH_FILTER
            | CLASS_MESH_RENDERER
            | CLASS_SKINNED_MESH_RENDERER => {}
            _ => continue,
        }

        let value = match sf.read_object(object) {
            Ok(v) => v,
            Err(e) => {
                log::debug!(
                    "preview: skipping object {} (class {}): {}",
                    object.path_id,
                    class_id,
                    e
                );
                continue;
            }
        };

        match class_id {
            CLASS_GAME_OBJECT => {
                let name = value.get("m_Name").and_then(text_of).unwrap_or_default();
                let active = read_bool(&value, "m_IsActive", true);
                game_objects.insert(object.path_id, GameObjectData { name, active });
            }
            CLASS_TRANSFORM | CLASS_RECT_TRANSFORM => {
                let game_object = read_local_pptr(&value, "m_GameObject");
                let father = read_local_pptr(&value, "m_Father");
                let pos = read_vec3(&value, "m_LocalPosition", [0.0, 0.0, 0.0]);
                let rot = read_quat(&value, "m_LocalRotation", [0.0, 0.0, 0.0, 1.0]);
                let scale = read_vec3(&value, "m_LocalScale", [1.0, 1.0, 1.0]);
                if game_object != 0 {
                    go_to_transform.insert(game_object, object.path_id);
                }
                transforms.insert(
                    object.path_id,
                    TransformData {
                        game_object,
                        father,
                        local: Mat4::from_trs(pos, rot, scale),
                    },
                );
            }
            CLASS_MATERIAL => {
                materials.insert(object.path_id, parse_material_color(&value));
            }
            CLASS_MESH => {
                if let Some(mesh) = parse_mesh(&value, little, resources) {
                    meshes.insert(object.path_id, mesh);
                }
            }
            CLASS_MESH_FILTER => {
                let go = read_local_pptr(&value, "m_GameObject");
                let mesh_id = read_local_pptr(&value, "m_Mesh");
                if go != 0 && mesh_id != 0 {
                    mesh_filters.insert(go, mesh_id);
                }
            }
            CLASS_MESH_RENDERER => {
                mesh_renderers.push(MeshRendererData {
                    game_object: read_local_pptr(&value, "m_GameObject"),
                    enabled: read_bool(&value, "m_Enabled", true),
                    materials: read_pptr_array(&value, "m_Materials"),
                });
            }
            CLASS_SKINNED_MESH_RENDERER => {
                skinned_renderers.push(SkinnedRendererData {
                    game_object: read_local_pptr(&value, "m_GameObject"),
                    enabled: read_bool(&value, "m_Enabled", true),
                    mesh: read_local_pptr(&value, "m_Mesh"),
                    materials: read_pptr_array(&value, "m_Materials"),
                    bones: read_pptr_array(&value, "m_Bones"),
                    root_bone: read_local_pptr(&value, "m_RootBone"),
                });
            }
            _ => {}
        }
    }

    // Resolve world matrices and effective active state for every transform (cycle-safe).
    let mut world_cache: HashMap<i64, (Mat4, bool)> = HashMap::with_capacity(transforms.len());
    let mut visiting = HashSet::new();
    let transform_ids: Vec<i64> = transforms.keys().copied().collect();
    for tid in transform_ids {
        resolve_transform(
            tid,
            &transforms,
            &game_objects,
            &mut world_cache,
            &mut visiting,
        );
    }

    let lookup_go_world = |go_id: i64| -> (Mat4, bool, String) {
        let name = game_objects
            .get(&go_id)
            .map(|g| g.name.clone())
            .unwrap_or_default();
        if let Some(&tid) = go_to_transform.get(&go_id) {
            if let Some(&(mat, active)) = world_cache.get(&tid) {
                return (mat, active, name);
            }
        }
        let go_active = game_objects.get(&go_id).is_none_or(|g| g.active);
        (Mat4::IDENTITY, go_active, name)
    };

    // Emit static MeshRenderers.
    for mr in &mesh_renderers {
        let Some(&mesh_id) = mesh_filters.get(&mr.game_object) else {
            continue;
        };
        let Some(mesh) = meshes.get(&mesh_id) else {
            continue;
        };
        if mesh.positions.is_empty() || mesh.submeshes.is_empty() {
            continue;
        }
        let (world, go_active, go_name) = lookup_go_world(mr.game_object);
        let active = mr.enabled && go_active;
        let nm = world.normal_matrix();
        let flip_winding = world.det3() < 0.0;

        let positions: Vec<[f32; 3]> = mesh
            .positions
            .iter()
            .map(|&p| world.transform_point(p))
            .collect();
        let mut normals = match &mesh.normals {
            Some(ns) if ns.len() == mesh.positions.len() => ns
                .iter()
                .map(|&n| {
                    let tn = transform_normal3(&nm, n);
                    if v3_len_sq(tn) > 1e-12 {
                        v3_normalize(tn)
                    } else {
                        [0.0, 0.0, 0.0]
                    }
                })
                .collect(),
            _ => vec![[0.0, 0.0, 0.0]; positions.len()],
        };

        let mut all_tris: Vec<Vec<[u32; 3]>> = mesh
            .submeshes
            .iter()
            .map(|tris| {
                if flip_winding {
                    tris.iter().map(|&[a, b, c]| [a, c, b]).collect()
                } else {
                    tris.clone()
                }
            })
            .collect();

        fill_missing_normals(&positions, &all_tris, &mut normals);

        let base_name = if !mesh.name.is_empty() {
            mesh.name.clone()
        } else {
            go_name
        };
        if emit_submeshes(
            &base_name,
            active,
            &positions,
            &normals,
            mesh.colors.as_deref(),
            &mut all_tris,
            &mr.materials,
            &materials,
            out_submeshes,
        ) {
            *out_mesh_count += 1;
            if active {
                *out_active_mesh_count += 1;
            }
        }
    }

    // Emit SkinnedMeshRenderers (with linear blend skinning when bones + bindposes + weights exist).
    for smr in &skinned_renderers {
        let Some(mesh) = meshes.get(&smr.mesh) else {
            continue;
        };
        if mesh.positions.is_empty() || mesh.submeshes.is_empty() {
            continue;
        }
        let (renderer_world, go_active, go_name) = lookup_go_world(smr.game_object);
        let fallback_world = if go_to_transform.contains_key(&smr.game_object) {
            renderer_world
        } else if smr.root_bone != 0 {
            world_cache
                .get(&smr.root_bone)
                .map(|(m, _)| *m)
                .unwrap_or(renderer_world)
        } else {
            renderer_world
        };
        let active = smr.enabled && go_active;

        let can_skin = !smr.bones.is_empty()
            && !mesh.bind_poses.is_empty()
            && mesh
                .bone_weights
                .as_ref()
                .is_some_and(|w| w.len() == mesh.positions.len())
            && mesh
                .bone_indices
                .as_ref()
                .is_some_and(|idx| idx.len() == mesh.positions.len());

        let (positions, mut normals, flip_winding) = if can_skin {
            let bone_count = smr.bones.len().min(mesh.bind_poses.len());
            let mut skin_mats = Vec::with_capacity(bone_count);
            for b in 0..bone_count {
                let bone_tid = smr.bones[b];
                let bone_world = world_cache
                    .get(&bone_tid)
                    .map(|(m, _)| *m)
                    .unwrap_or(fallback_world);
                skin_mats.push(bone_world.mul(&mesh.bind_poses[b]));
            }
            let weights = mesh.bone_weights.as_ref().unwrap();
            let indices = mesh.bone_indices.as_ref().unwrap();
            let src_normals = mesh.normals.as_deref();
            let fallback_nm = fallback_world.normal_matrix();

            let mut out_pos = Vec::with_capacity(mesh.positions.len());
            let mut out_norm = Vec::with_capacity(mesh.positions.len());

            for i in 0..mesh.positions.len() {
                let p = mesh.positions[i];
                let n = src_normals
                    .and_then(|ns| ns.get(i).copied())
                    .unwrap_or([0.0, 0.0, 0.0]);
                let w = weights[i];
                let idx = indices[i];

                let mut acc_p = [0.0f32; 3];
                let mut acc_n = [0.0f32; 3];
                let mut w_sum = 0.0f32;

                for k in 0..4 {
                    let wk = w[k];
                    let bi = idx[k] as usize;
                    if wk > 0.0 && wk.is_finite() && bi < skin_mats.len() {
                        let sp = skin_mats[bi].transform_point(p);
                        acc_p = v3_add(acc_p, v3_scale(sp, wk));
                        if v3_len_sq(n) > 1e-12 {
                            let sn = skin_mats[bi].transform_vec3(n);
                            acc_n = v3_add(acc_n, v3_scale(sn, wk));
                        }
                        w_sum += wk;
                    }
                }

                if w_sum > 1e-4 {
                    let inv_w = w_sum.recip();
                    out_pos.push(v3_scale(acc_p, inv_w));
                    if v3_len_sq(acc_n) > 1e-12 {
                        out_norm.push(v3_normalize(acc_n));
                    } else {
                        out_norm.push([0.0, 0.0, 0.0]);
                    }
                } else {
                    out_pos.push(fallback_world.transform_point(p));
                    if v3_len_sq(n) > 1e-12 {
                        let tn = transform_normal3(&fallback_nm, n);
                        out_norm.push(if v3_len_sq(tn) > 1e-12 {
                            v3_normalize(tn)
                        } else {
                            [0.0, 0.0, 0.0]
                        });
                    } else {
                        out_norm.push([0.0, 0.0, 0.0]);
                    }
                }
            }
            (out_pos, out_norm, false)
        } else {
            let nm = fallback_world.normal_matrix();
            let pos = mesh
                .positions
                .iter()
                .map(|&p| fallback_world.transform_point(p))
                .collect();
            let norm = match &mesh.normals {
                Some(ns) if ns.len() == mesh.positions.len() => ns
                    .iter()
                    .map(|&n| {
                        let tn = transform_normal3(&nm, n);
                        if v3_len_sq(tn) > 1e-12 {
                            v3_normalize(tn)
                        } else {
                            [0.0, 0.0, 0.0]
                        }
                    })
                    .collect(),
                _ => vec![[0.0, 0.0, 0.0]; mesh.positions.len()],
            };
            (pos, norm, fallback_world.det3() < 0.0)
        };

        let mut all_tris: Vec<Vec<[u32; 3]>> = mesh
            .submeshes
            .iter()
            .map(|tris| {
                if flip_winding {
                    tris.iter().map(|&[a, b, c]| [a, c, b]).collect()
                } else {
                    tris.clone()
                }
            })
            .collect();

        fill_missing_normals(&positions, &all_tris, &mut normals);

        let base_name = if !mesh.name.is_empty() {
            mesh.name.clone()
        } else {
            go_name
        };
        if emit_submeshes(
            &base_name,
            active,
            &positions,
            &normals,
            mesh.colors.as_deref(),
            &mut all_tris,
            &smr.materials,
            &materials,
            out_submeshes,
        ) {
            *out_mesh_count += 1;
            if active {
                *out_active_mesh_count += 1;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_submeshes(
    base_name: &str,
    active: bool,
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    colors: Option<&[[f32; 3]]>,
    submesh_tris: &mut [Vec<[u32; 3]>],
    renderer_materials: &[i64],
    material_colors: &HashMap<i64, [f32; 3]>,
    out_submeshes: &mut Vec<RenderSubMesh>,
) -> bool {
    let mut emitted_any = false;
    let total_subs = submesh_tris.len();
    for (sub_idx, tris) in submesh_tris.iter_mut().enumerate() {
        if tris.is_empty() {
            continue;
        }
        let mat_id = renderer_materials
            .get(sub_idx)
            .or_else(|| renderer_materials.last())
            .copied()
            .unwrap_or(0);
        let color = material_colors
            .get(&mat_id)
            .copied()
            .unwrap_or(DEFAULT_MAT_COLOR);
        let name = if total_subs > 1 {
            format!("{base_name}[{sub_idx}]")
        } else {
            base_name.to_string()
        };
        // Compact vertices referenced by this submesh so multi-submesh meshes don't duplicate unused vertices.
        let (sub_pos, sub_norm, sub_col, remapped_tris) =
            compact_submesh(positions, normals, colors, tris);
        if remapped_tris.is_empty() {
            continue;
        }
        out_submeshes.push(RenderSubMesh {
            name,
            active,
            color,
            positions: sub_pos,
            normals: sub_norm,
            colors: sub_col,
            triangles: remapped_tris,
        });
        emitted_any = true;
    }
    emitted_any
}

#[allow(clippy::type_complexity)]
fn compact_submesh(
    positions: &[[f32; 3]],
    normals: &[[f32; 3]],
    colors: Option<&[[f32; 3]]>,
    tris: &[[u32; 3]],
) -> (
    Vec<[f32; 3]>,
    Vec<[f32; 3]>,
    Option<Vec<[f32; 3]>>,
    Vec<[u32; 3]>,
) {
    let mut remap: HashMap<u32, u32> = HashMap::new();
    let mut out_pos = Vec::new();
    let mut out_norm = Vec::new();
    let mut out_col = colors.map(|_| Vec::new());
    let mut out_tris = Vec::with_capacity(tris.len());
    let vert_count = positions.len() as u32;

    for &[a, b, c] in tris {
        if a >= vert_count || b >= vert_count || c >= vert_count {
            continue;
        }
        let mut tri = [0u32; 3];
        for (slot, orig) in tri.iter_mut().zip([a, b, c]) {
            let new_idx = *remap.entry(orig).or_insert_with(|| {
                let idx = out_pos.len() as u32;
                let oi = orig as usize;
                out_pos.push(positions[oi]);
                out_norm.push(normals[oi]);
                if let (Some(src), Some(dst)) = (colors, out_col.as_mut()) {
                    dst.push(src[oi]);
                }
                idx
            });
            *slot = new_idx;
        }
        out_tris.push(tri);
    }
    (out_pos, out_norm, out_col, out_tris)
}

fn fill_missing_normals(
    positions: &[[f32; 3]],
    submeshes: &[Vec<[u32; 3]>],
    normals: &mut [[f32; 3]],
) {
    let needs_fill = normals.iter().any(|n| v3_len_sq(*n) < 1e-8);
    if !needs_fill {
        return;
    }
    let mut accum = vec![[0.0f32; 3]; positions.len()];
    let count = positions.len();
    for tris in submeshes {
        for &[a, b, c] in tris {
            let (ia, ib, ic) = (a as usize, b as usize, c as usize);
            if ia >= count || ib >= count || ic >= count {
                continue;
            }
            // Unity left-handed CW winding: outward normal is cross(v1 - v0, v2 - v0).
            let e1 = v3_sub(positions[ib], positions[ia]);
            let e2 = v3_sub(positions[ic], positions[ia]);
            let fn_area = v3_cross(e1, e2);
            accum[ia] = v3_add(accum[ia], fn_area);
            accum[ib] = v3_add(accum[ib], fn_area);
            accum[ic] = v3_add(accum[ic], fn_area);
        }
    }
    for (n, acc) in normals.iter_mut().zip(accum) {
        if v3_len_sq(*n) < 1e-8 {
            *n = v3_normalize(acc);
        }
    }
}

fn resolve_transform(
    tid: i64,
    transforms: &HashMap<i64, TransformData>,
    game_objects: &HashMap<i64, GameObjectData>,
    cache: &mut HashMap<i64, (Mat4, bool)>,
    visiting: &mut HashSet<i64>,
) -> (Mat4, bool) {
    if let Some(&res) = cache.get(&tid) {
        return res;
    }
    let Some(t) = transforms.get(&tid) else {
        return (Mat4::IDENTITY, true);
    };
    let own_active = game_objects.get(&t.game_object).is_none_or(|g| g.active);
    if !visiting.insert(tid) {
        // Cycle detected: treat this node as a local root.
        return (t.local, own_active);
    }
    let res = if t.father != 0 && transforms.contains_key(&t.father) {
        let (parent_world, parent_active) =
            resolve_transform(t.father, transforms, game_objects, cache, visiting);
        (parent_world.mul(&t.local), parent_active && own_active)
    } else {
        (t.local, own_active)
    };
    visiting.remove(&tid);
    cache.insert(tid, res);
    res
}

fn read_local_pptr(value: &Val, field: &str) -> i64 {
    let Some(pptr) = value.get(field) else {
        return 0;
    };
    let file_id = pptr.get("m_FileID").and_then(as_i64).unwrap_or(0);
    if file_id != 0 {
        return 0;
    }
    pptr_path_id(pptr).unwrap_or(0)
}

fn read_pptr_array(value: &Val, field: &str) -> Vec<i64> {
    value
        .get(field)
        .and_then(Val::as_arr)
        .map(|items| {
            items
                .iter()
                .map(|p| {
                    let file_id = p.get("m_FileID").and_then(as_i64).unwrap_or(0);
                    if file_id == 0 {
                        pptr_path_id(p).unwrap_or(0)
                    } else {
                        0
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

fn read_bool(value: &Val, field: &str, default: bool) -> bool {
    match value.get(field) {
        Some(Val::Bool(b)) => *b,
        Some(other) => other.as_i64().map_or(default, |v| v != 0),
        None => default,
    }
}

fn read_f32_field(value: &Val, field: &str, default: f32) -> f32 {
    value
        .get(field)
        .and_then(as_f64)
        .map(|v| {
            let f = v as f32;
            if f.is_finite() {
                f
            } else {
                default
            }
        })
        .unwrap_or(default)
}

fn read_vec3(value: &Val, field: &str, default: [f32; 3]) -> [f32; 3] {
    let Some(v) = value.get(field) else {
        return default;
    };
    [
        read_f32_field(v, "x", default[0]),
        read_f32_field(v, "y", default[1]),
        read_f32_field(v, "z", default[2]),
    ]
}

fn read_quat(value: &Val, field: &str, default: [f32; 4]) -> [f32; 4] {
    let Some(v) = value.get(field) else {
        return default;
    };
    [
        read_f32_field(v, "x", default[0]),
        read_f32_field(v, "y", default[1]),
        read_f32_field(v, "z", default[2]),
        read_f32_field(v, "w", default[3]),
    ]
}

fn parse_material_color(value: &Val) -> [f32; 3] {
    const COLOR_KEYS: [&str; 5] = [
        "_Color",
        "_MainColor",
        "_BaseColor",
        "_ColorDim",
        "_TintColor",
    ];
    let Some(colors) = value
        .get("m_SavedProperties")
        .and_then(|p| p.get("m_Colors"))
        .and_then(Val::as_arr)
    else {
        return DEFAULT_MAT_COLOR;
    };

    let mut found: HashMap<String, [f32; 3]> = HashMap::new();
    for entry in colors {
        let Some(name) = entry.get("first").and_then(text_of) else {
            continue;
        };
        let Some(rgba) = entry.get("second") else {
            continue;
        };
        let r = read_f32_field(rgba, "r", -1.0);
        let g = read_f32_field(rgba, "g", -1.0);
        let b = read_f32_field(rgba, "b", -1.0);
        if r >= 0.0 && g >= 0.0 && b >= 0.0 {
            found.insert(
                name,
                [r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0)],
            );
        }
    }

    for key in COLOR_KEYS {
        if let Some(&rgb) = found.get(key) {
            if rgb[0].max(rgb[1]).max(rgb[2]) > 0.03 {
                return rgb;
            }
        }
    }
    DEFAULT_MAT_COLOR
}

fn extract_bytes(value: &Val) -> Option<Vec<u8>> {
    match value {
        // A mesh's `m_DataSize` is `TypelessData`, which the value tree keeps apart from a
        // plain byte vector: both are raw bytes to the reader.
        Val::Bytes(b) | Val::Typeless(b) => Some(b.clone()),
        Val::Arr(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(item.as_i64()? as u8);
            }
            Some(out)
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct ChannelInfo {
    stream: usize,
    offset: usize,
    format: u8,
    components: usize,
}

fn vertex_format_elem_bytes(format: u8) -> usize {
    match format {
        0 | 10 | 11 => 4,       // F32, UInt32, SInt32
        1 | 4 | 5 | 8 | 9 => 2, // F16, UNorm16, SNorm16, UInt16, SInt16
        2 | 3 | 6 | 7 => 1,     // UNorm8, SNorm8, UInt8, SInt8
        _ => 4,
    }
}

fn read_u16(buf: &[u8], at: usize, little: bool) -> u16 {
    let bytes: [u8; 2] = [buf[at], buf[at + 1]];
    if little {
        u16::from_le_bytes(bytes)
    } else {
        u16::from_be_bytes(bytes)
    }
}

fn read_u32(buf: &[u8], at: usize, little: bool) -> u32 {
    let bytes: [u8; 4] = [buf[at], buf[at + 1], buf[at + 2], buf[at + 3]];
    if little {
        u32::from_le_bytes(bytes)
    } else {
        u32::from_be_bytes(bytes)
    }
}

fn read_channel_f32(buf: &[u8], at: usize, format: u8, little: bool) -> f32 {
    let v = match format {
        0 => f32::from_bits(read_u32(buf, at, little)),
        1 => f16_to_f32(read_u16(buf, at, little)),
        2 => f32::from(buf[at]) / 255.0,
        3 => (f32::from(buf[at] as i8) / 127.0).max(-1.0),
        4 => f32::from(read_u16(buf, at, little)) / 65535.0,
        5 => (f32::from(read_u16(buf, at, little) as i16) / 32767.0).max(-1.0),
        6 => f32::from(buf[at]),
        7 => f32::from(buf[at] as i8),
        8 => f32::from(read_u16(buf, at, little)),
        9 => f32::from(read_u16(buf, at, little) as i16),
        10 => read_u32(buf, at, little) as f32,
        11 => (read_u32(buf, at, little) as i32) as f32,
        _ => 0.0,
    };
    finite_or_zero(v)
}

fn read_channel_u32(buf: &[u8], at: usize, format: u8, little: bool) -> u32 {
    match format {
        2 | 6 => u32::from(buf[at]),
        3 | 7 => (buf[at] as i8).max(0) as u32,
        4 | 8 => u32::from(read_u16(buf, at, little)),
        5 | 9 => (read_u16(buf, at, little) as i16).max(0) as u32,
        10 => read_u32(buf, at, little),
        11 => (read_u32(buf, at, little) as i32).max(0) as u32,
        0 => finite_or_zero(f32::from_bits(read_u32(buf, at, little))).max(0.0) as u32,
        1 => finite_or_zero(f16_to_f32(read_u16(buf, at, little))).max(0.0) as u32,
        _ => 0,
    }
}

fn parse_mesh(
    value: &Val,
    little: bool,
    resources: &HashMap<String, Vec<u8>>,
) -> Option<ParsedMesh> {
    let name = value.get("m_Name").and_then(text_of).unwrap_or_default();

    let vd = value.get("m_VertexData")?;
    let vertex_count = vd.get("m_VertexCount").and_then(as_i64).unwrap_or(0);
    if vertex_count <= 0 {
        return None;
    }
    let vertex_count = vertex_count as usize;

    // Resolve raw vertex buffer: inline `m_VertexData.m_DataSize` or external `m_StreamData` in `.resS`.
    let inline_bytes = vd
        .get("m_DataSize")
        .and_then(extract_bytes)
        .unwrap_or_default();
    let vbuf_owned: Vec<u8>;
    let vbuf: &[u8] = if !inline_bytes.is_empty() {
        vbuf_owned = inline_bytes;
        &vbuf_owned
    } else {
        let sd = value.get("m_StreamData")?;
        let path = sd.get("path").and_then(text_of).unwrap_or_default();
        let offset = sd.get("offset").and_then(as_i64).unwrap_or(0).max(0) as usize;
        let size = sd.get("size").and_then(as_i64).unwrap_or(0).max(0) as usize;
        let blob = lookup_resource(resources, &path)?;
        let end = offset.checked_add(size)?;
        blob.get(offset..end)?
    };

    // Parse `m_Channels`.
    let raw_channels = vd.get("m_Channels").and_then(Val::as_arr)?;
    let mut channels: Vec<Option<ChannelInfo>> = Vec::with_capacity(raw_channels.len());
    let mut max_stream = 0usize;
    for ch in raw_channels {
        let raw_dim = ch.get("dimension").and_then(as_i64).unwrap_or(0) as u8;
        let components = usize::from(raw_dim & 0x0f);
        if components == 0 {
            channels.push(None);
            continue;
        }
        let stream = ch.get("stream").and_then(as_i64).unwrap_or(0).max(0) as usize;
        let offset = ch.get("offset").and_then(as_i64).unwrap_or(0).max(0) as usize;
        let format = ch.get("format").and_then(as_i64).unwrap_or(0) as u8;
        max_stream = max_stream.max(stream);
        channels.push(Some(ChannelInfo {
            stream,
            offset,
            format,
            components,
        }));
    }

    // Compute per-stream strides and start offsets (supporting optional `m_Streams` from older trees).
    let stream_count = max_stream + 1;
    let mut stream_strides = vec![0usize; stream_count];
    let mut explicit_offsets: Vec<Option<usize>> = vec![None; stream_count];

    if let Some(streams_arr) = vd.get("m_Streams").and_then(Val::as_arr) {
        for (s_idx, s) in streams_arr.iter().enumerate() {
            if s_idx >= stream_count {
                break;
            }
            let stride = s.get("stride").and_then(as_i64).unwrap_or(0).max(0) as usize;
            let offset = s.get("offset").and_then(as_i64).unwrap_or(0).max(0) as usize;
            if stride > 0 {
                stream_strides[s_idx] = stride;
                explicit_offsets[s_idx] = Some(offset);
            }
        }
    }

    for ch in channels.iter().flatten() {
        let end = ch.offset + ch.components * vertex_format_elem_bytes(ch.format);
        if end > stream_strides[ch.stream] {
            stream_strides[ch.stream] = end;
        }
    }

    // Unity aligns each stream start to 16 bytes inside `m_DataSize`.
    let mut stream_offsets = vec![0usize; stream_count];
    let mut cursor_aligned = 0usize;
    let mut cursor_tight = 0usize;
    for s in 0..stream_count {
        if let Some(off) = explicit_offsets[s] {
            stream_offsets[s] = off;
            let bytes = stream_strides[s].saturating_mul(vertex_count);
            cursor_aligned = (off.saturating_add(bytes) + 15) & !15;
            cursor_tight = off.saturating_add(bytes);
            continue;
        }
        let stride = stream_strides[s];
        if stride == 0 {
            continue;
        }
        let stream_bytes = stride.saturating_mul(vertex_count);
        if cursor_aligned.saturating_add(stream_bytes) <= vbuf.len() {
            stream_offsets[s] = cursor_aligned;
            let next = cursor_aligned.saturating_add(stream_bytes);
            cursor_aligned = (next + 15) & !15;
            cursor_tight = next;
        } else {
            stream_offsets[s] = cursor_tight;
            let next = cursor_tight.saturating_add(stream_bytes);
            cursor_tight = next;
            cursor_aligned = (next + 15) & !15;
        }
    }

    let channel_at = |ch: ChannelInfo, v_idx: usize, comp: usize| -> Option<usize> {
        let base = stream_offsets.get(ch.stream).copied()?;
        let stride = stream_strides.get(ch.stream).copied()?;
        let elem = vertex_format_elem_bytes(ch.format);
        let off = base
            .checked_add(v_idx.checked_mul(stride)?)?
            .checked_add(ch.offset)?
            .checked_add(comp.checked_mul(elem)?)?;
        if off.checked_add(elem)? <= vbuf.len() {
            Some(off)
        } else {
            None
        }
    };

    // Channel 0: Position (required).
    let pos_ch = channels.first().and_then(|c| *c)?;
    if pos_ch.components < 3 {
        return None;
    }
    let mut positions = Vec::with_capacity(vertex_count);
    for v in 0..vertex_count {
        let x = channel_at(pos_ch, v, 0)
            .map_or(0.0, |o| read_channel_f32(vbuf, o, pos_ch.format, little));
        let y = channel_at(pos_ch, v, 1)
            .map_or(0.0, |o| read_channel_f32(vbuf, o, pos_ch.format, little));
        let z = channel_at(pos_ch, v, 2)
            .map_or(0.0, |o| read_channel_f32(vbuf, o, pos_ch.format, little));
        positions.push([x, y, z]);
    }

    // Channel 1: Normal (optional).
    let normals = channels
        .get(1)
        .and_then(|c| *c)
        .filter(|c| c.components >= 3)
        .map(|ch| {
            let mut out = Vec::with_capacity(vertex_count);
            for v in 0..vertex_count {
                let x = channel_at(ch, v, 0)
                    .map_or(0.0, |o| read_channel_f32(vbuf, o, ch.format, little));
                let y = channel_at(ch, v, 1)
                    .map_or(0.0, |o| read_channel_f32(vbuf, o, ch.format, little));
                let z = channel_at(ch, v, 2)
                    .map_or(0.0, |o| read_channel_f32(vbuf, o, ch.format, little));
                out.push([x, y, z]);
            }
            out
        });

    // Channel 3: Vertex Color (optional).
    let colors = channels
        .get(3)
        .and_then(|c| *c)
        .filter(|c| c.components >= 3)
        .map(|ch| {
            let mut out = Vec::with_capacity(vertex_count);
            for v in 0..vertex_count {
                let r = channel_at(ch, v, 0)
                    .map_or(1.0, |o| read_channel_f32(vbuf, o, ch.format, little))
                    .clamp(0.0, 1.0);
                let g = channel_at(ch, v, 1)
                    .map_or(1.0, |o| read_channel_f32(vbuf, o, ch.format, little))
                    .clamp(0.0, 1.0);
                let b = channel_at(ch, v, 2)
                    .map_or(1.0, |o| read_channel_f32(vbuf, o, ch.format, little))
                    .clamp(0.0, 1.0);
                out.push([r, g, b]);
            }
            out
        });

    // Channels 12 & 13 (Unity 2019+) or legacy `m_Skin` for bone weights & indices.
    let (bone_weights, bone_indices) = match (
        channels.get(12).and_then(|c| *c),
        channels.get(13).and_then(|c| *c),
    ) {
        (Some(w_ch), Some(i_ch)) => {
            let mut weights = Vec::with_capacity(vertex_count);
            let mut indices = Vec::with_capacity(vertex_count);
            let w_comps = w_ch.components.min(4);
            let i_comps = i_ch.components.min(4);
            for v in 0..vertex_count {
                let mut w = [0.0f32; 4];
                let mut idx = [0u32; 4];
                for (c, slot) in w.iter_mut().enumerate().take(w_comps) {
                    *slot = channel_at(w_ch, v, c)
                        .map_or(0.0, |o| read_channel_f32(vbuf, o, w_ch.format, little));
                }
                for (c, slot) in idx.iter_mut().enumerate().take(i_comps) {
                    *slot = channel_at(i_ch, v, c)
                        .map_or(0, |o| read_channel_u32(vbuf, o, i_ch.format, little));
                }
                weights.push(w);
                indices.push(idx);
            }
            (Some(weights), Some(indices))
        }
        _ => parse_legacy_skin(value, vertex_count),
    };

    // Parse `m_BindPose`.
    let bind_poses = parse_bind_poses(value);

    // Parse `m_IndexBuffer`, `m_IndexFormat`, and `m_SubMeshes`.
    let index_buf = value
        .get("m_IndexBuffer")
        .and_then(extract_bytes)
        .unwrap_or_default();
    let index_format = value.get("m_IndexFormat").and_then(as_i64).unwrap_or(0);
    let idx_bytes: usize = if index_format == 1 { 4 } else { 2 };

    let mut ranges: Vec<SubMeshRange> = Vec::new();
    if let Some(subs) = value.get("m_SubMeshes").and_then(Val::as_arr) {
        for sub in subs {
            let first_byte = sub.get("firstByte").and_then(as_i64).unwrap_or(0).max(0) as usize;
            let index_count = sub.get("indexCount").and_then(as_i64).unwrap_or(0).max(0) as usize;
            let topology = sub.get("topology").and_then(as_i64).unwrap_or(0) as i32;
            let base_vertex = sub.get("baseVertex").and_then(as_i64).unwrap_or(0).max(0) as u32;
            ranges.push(SubMeshRange {
                first_byte,
                index_count,
                topology,
                base_vertex,
            });
        }
    }
    if ranges.is_empty() && !index_buf.is_empty() {
        ranges.push(SubMeshRange {
            first_byte: 0,
            index_count: index_buf.len() / idx_bytes,
            topology: 0,
            base_vertex: 0,
        });
    }

    let read_index = |byte_pos: usize| -> Option<u32> {
        if idx_bytes == 4 {
            if byte_pos.checked_add(4)? <= index_buf.len() {
                Some(read_u32(&index_buf, byte_pos, little))
            } else {
                None
            }
        } else if byte_pos.checked_add(2)? <= index_buf.len() {
            Some(u32::from(read_u16(&index_buf, byte_pos, little)))
        } else {
            None
        }
    };

    let mut submeshes = Vec::with_capacity(ranges.len());
    for range in ranges {
        let mut tris = Vec::new();
        match range.topology {
            0 => {
                // Triangles
                let tri_count = range.index_count / 3;
                tris.reserve(tri_count);
                for t in 0..tri_count {
                    let b0 = range.first_byte + (t * 3) * idx_bytes;
                    let (Some(i0), Some(i1), Some(i2)) = (
                        read_index(b0),
                        read_index(b0 + idx_bytes),
                        read_index(b0 + idx_bytes * 2),
                    ) else {
                        break;
                    };
                    let a = i0.saturating_add(range.base_vertex);
                    let b = i1.saturating_add(range.base_vertex);
                    let c = i2.saturating_add(range.base_vertex);
                    if (a as usize) < vertex_count
                        && (b as usize) < vertex_count
                        && (c as usize) < vertex_count
                    {
                        tris.push([a, b, c]);
                    }
                }
            }
            2 => {
                // Quads -> split into 2 triangles (0, 1, 2) and (0, 2, 3)
                let quad_count = range.index_count / 4;
                tris.reserve(quad_count * 2);
                for q in 0..quad_count {
                    let b0 = range.first_byte + (q * 4) * idx_bytes;
                    let (Some(i0), Some(i1), Some(i2), Some(i3)) = (
                        read_index(b0),
                        read_index(b0 + idx_bytes),
                        read_index(b0 + idx_bytes * 2),
                        read_index(b0 + idx_bytes * 3),
                    ) else {
                        break;
                    };
                    let a = i0.saturating_add(range.base_vertex);
                    let b = i1.saturating_add(range.base_vertex);
                    let c = i2.saturating_add(range.base_vertex);
                    let d = i3.saturating_add(range.base_vertex);
                    if (a as usize) < vertex_count
                        && (b as usize) < vertex_count
                        && (c as usize) < vertex_count
                        && (d as usize) < vertex_count
                    {
                        tris.push([a, b, c]);
                        tris.push([a, c, d]);
                    }
                }
            }
            _ => {}
        }
        submeshes.push(tris);
    }

    Some(ParsedMesh {
        name,
        positions,
        normals,
        colors,
        bone_weights,
        bone_indices,
        bind_poses,
        submeshes,
    })
}

type SkinPair = (Option<Vec<[f32; 4]>>, Option<Vec<[u32; 4]>>);

fn parse_legacy_skin(value: &Val, vertex_count: usize) -> SkinPair {
    let Some(skin) = value.get("m_Skin").and_then(Val::as_arr) else {
        return (None, None);
    };
    if skin.len() != vertex_count {
        return (None, None);
    }
    let mut weights = Vec::with_capacity(vertex_count);
    let mut indices = Vec::with_capacity(vertex_count);
    for entry in skin {
        let w = [
            read_f32_field(entry, "weight[0]", 0.0),
            read_f32_field(entry, "weight[1]", 0.0),
            read_f32_field(entry, "weight[2]", 0.0),
            read_f32_field(entry, "weight[3]", 0.0),
        ];
        let idx = [
            entry
                .get("boneIndex[0]")
                .and_then(as_i64)
                .unwrap_or(0)
                .max(0) as u32,
            entry
                .get("boneIndex[1]")
                .and_then(as_i64)
                .unwrap_or(0)
                .max(0) as u32,
            entry
                .get("boneIndex[2]")
                .and_then(as_i64)
                .unwrap_or(0)
                .max(0) as u32,
            entry
                .get("boneIndex[3]")
                .and_then(as_i64)
                .unwrap_or(0)
                .max(0) as u32,
        ];
        weights.push(w);
        indices.push(idx);
    }
    (Some(weights), Some(indices))
}

fn parse_bind_poses(value: &Val) -> Vec<Mat4> {
    let Some(arr) = value.get("m_BindPose").and_then(Val::as_arr) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for m in arr {
        // Unity Matrix4x4f: eRC is row R, column C -> column-major m[C][R].
        let e = |name: &str, default: f32| read_f32_field(m, name, default);
        out.push(Mat4([
            [e("e00", 1.0), e("e10", 0.0), e("e20", 0.0), e("e30", 0.0)],
            [e("e01", 0.0), e("e11", 1.0), e("e21", 0.0), e("e31", 0.0)],
            [e("e02", 0.0), e("e12", 0.0), e("e22", 1.0), e("e32", 0.0)],
            [e("e03", 0.0), e("e13", 0.0), e("e23", 0.0), e("e33", 1.0)],
        ]));
    }
    out
}

fn compute_scene_aabb(submeshes: &[RenderSubMesh]) -> ([f32; 3], [f32; 3]) {
    let has_active_verts = submeshes
        .iter()
        .any(|s| s.active && !s.positions.is_empty());
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    let mut any = false;

    for sub in submeshes {
        if has_active_verts && !sub.active {
            continue;
        }
        for &p in &sub.positions {
            if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
                continue;
            }
            for axis in 0..3 {
                min[axis] = min[axis].min(p[axis]);
                max[axis] = max[axis].max(p[axis]);
            }
            any = true;
        }
    }

    if any {
        (min, max)
    } else {
        ([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5])
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Camera & pure-Rust software 3D rasterizer

/// Preset camera viewpoints around the avatar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewPreset {
    Front,
    Back,
    Left,
    Right,
}

/// Orbit camera in Unity left-handed coordinates (`+Z` avatar front, `+Y` up, `-X` screen right).
#[derive(Debug, Clone, PartialEq)]
pub struct Camera {
    pub target: [f32; 3],
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub fov_y_deg: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: [0.0, 0.85, 0.0],
            distance: 2.6,
            yaw: 0.0,
            pitch: 0.12,
            fov_y_deg: 40.0,
        }
    }
}

impl Camera {
    /// Frames an axis-aligned bounding box from the front (`yaw = 0`, slight downward pitch).
    pub fn from_aabb(aabb_min: [f32; 3], aabb_max: [f32; 3]) -> Self {
        let target = [
            (aabb_min[0] + aabb_max[0]) * 0.5,
            (aabb_min[1] + aabb_max[1]) * 0.5,
            (aabb_min[2] + aabb_max[2]) * 0.5,
        ];
        let ext = v3_sub(aabb_max, aabb_min);
        let radius = (0.5 * v3_len_sq(ext).sqrt()).max(0.1);
        let fov_y_deg = 40.0f32;
        let half_fov = (fov_y_deg.to_radians() * 0.5).sin().max(0.1);
        let distance = (radius / half_fov * 1.15).max(0.25);
        Self {
            target,
            distance,
            yaw: 0.0,
            pitch: 0.12,
            fov_y_deg,
        }
    }

    pub fn eye(&self) -> [f32; 3] {
        let cp = self.pitch.cos();
        let offset = [
            self.yaw.sin() * cp * self.distance,
            self.pitch.sin() * self.distance,
            self.yaw.cos() * cp * self.distance,
        ];
        v3_add(self.target, offset)
    }

    /// Returns orthonormal `(eye, right, up, forward)` in Unity left-handed world coordinates.
    ///
    /// At `yaw = 0, pitch = 0`, `eye = target + (0, 0, +d)`, `forward = (0, 0, -1)`,
    /// `right = cross(world_up, forward) = (-1, 0, 0)`, and `up = (0, +1, 0)`.
    pub fn basis(&self) -> ([f32; 3], [f32; 3], [f32; 3], [f32; 3]) {
        let eye = self.eye();
        let forward = v3_normalize(v3_sub(self.target, eye));
        let world_up = [0.0, 1.0, 0.0];
        let right = v3_normalize(v3_cross(world_up, forward));
        let up = v3_normalize(v3_cross(forward, right));
        (eye, right, up, forward)
    }

    /// Projects a world-space point into `(screen_x, screen_y, cam_z)` for a viewport of `(width, height)`.
    /// Returns `None` if the point is behind the near plane.
    #[allow(dead_code)]
    pub fn project_point(&self, point: [f32; 3], width: usize, height: usize) -> Option<[f32; 3]> {
        if width == 0 || height == 0 {
            return None;
        }
        let (eye, right, up, forward) = self.basis();
        let rel = v3_sub(point, eye);
        let cx = v3_dot(rel, right);
        let cy = v3_dot(rel, up);
        let cz = v3_dot(rel, forward);
        let near = self.near_plane();
        if cz < near {
            return None;
        }
        let focal = self.focal_length(height);
        let sx = width as f32 * 0.5 + (cx / cz) * focal;
        let sy = height as f32 * 0.5 - (cy / cz) * focal;
        Some([sx, sy, cz])
    }

    pub fn orbit(&mut self, delta_x: f32, delta_y: f32) {
        const SENSITIVITY: f32 = 0.008;
        self.yaw += delta_x * SENSITIVITY;
        self.pitch = (self.pitch + delta_y * SENSITIVITY).clamp(-PI * 0.5 + 0.05, PI * 0.5 - 0.05);
    }

    pub fn pan(&mut self, delta_x: f32, delta_y: f32, viewport_height: f32) {
        let (_, right, up, _) = self.basis();
        let h = viewport_height.max(1.0);
        let world_per_pixel = (2.0 * self.distance * (self.fov_y_deg.to_radians() * 0.5).tan()) / h;
        self.target = v3_sub(self.target, v3_scale(right, delta_x * world_per_pixel));
        self.target = v3_add(self.target, v3_scale(up, delta_y * world_per_pixel));
    }

    pub fn zoom(&mut self, scroll_delta_y: f32) {
        let factor = (-scroll_delta_y * 0.0025).exp();
        self.distance = (self.distance * factor).clamp(0.1, 200.0);
    }

    pub fn set_preset(&mut self, preset: ViewPreset) {
        self.pitch = 0.12;
        self.yaw = match preset {
            ViewPreset::Front => 0.0,
            ViewPreset::Back => PI,
            ViewPreset::Left => PI * 0.5,
            ViewPreset::Right => -PI * 0.5,
        };
    }

    pub fn reset_to_aabb(&mut self, aabb_min: [f32; 3], aabb_max: [f32; 3]) {
        *self = Self::from_aabb(aabb_min, aabb_max);
    }

    #[inline]
    fn near_plane(&self) -> f32 {
        (self.distance * 0.01).clamp(0.01, 0.2)
    }

    #[inline]
    fn focal_length(&self, height: usize) -> f32 {
        (height as f32 * 0.5) / (self.fov_y_deg.to_radians() * 0.5).tan().max(1e-4)
    }
}

/// Configurable software rasterizer display options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderOptions {
    pub wireframe: bool,
    pub show_inactive: bool,
    pub cull_backface: bool,
    pub show_grid: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            wireframe: false,
            show_inactive: false,
            cull_backface: false,
            show_grid: true,
        }
    }
}

#[derive(Clone, Copy)]
struct ClipVertex {
    cam: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
}

#[derive(Clone, Copy)]
struct ScreenVertex {
    sx: f32,
    sy: f32,
    inv_z: f32,
    normal: [f32; 3],
    color: [f32; 3],
}

struct Framebuffer {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
    zbuf: Vec<f32>,
    focal: f32,
    half_w: f32,
    half_h: f32,
    key_dir: [f32; 3],
    fill_dir: [f32; 3],
    view_dir: [f32; 3],
    cull_backface: bool,
    wireframe: bool,
}

impl Framebuffer {
    fn new(width: usize, height: usize, camera: &Camera, options: &RenderOptions) -> Self {
        let pixel_count = width * height;
        let mut rgba = vec![0u8; pixel_count * 4];
        // Clean dark slate vertical background gradient.
        for y in 0..height {
            let t = if height > 1 {
                y as f32 / (height - 1) as f32
            } else {
                0.0
            };
            let r = (38.0 + (22.0 - 38.0) * t) as u8;
            let g = (43.0 + (25.0 - 43.0) * t) as u8;
            let b = (54.0 + (33.0 - 54.0) * t) as u8;
            let row_start = y * width * 4;
            for x in 0..width {
                let idx = row_start + x * 4;
                rgba[idx] = r;
                rgba[idx + 1] = g;
                rgba[idx + 2] = b;
                rgba[idx + 3] = 255;
            }
        }
        let (_, right, up, forward) = camera.basis();
        let view_dir = v3_scale(forward, -1.0);
        let key_dir = v3_normalize(v3_add(
            v3_add(v3_scale(right, 0.45), v3_scale(up, 0.65)),
            v3_scale(view_dir, 0.60),
        ));
        let fill_dir = v3_normalize(v3_add(
            v3_add(v3_scale(right, -0.65), v3_scale(up, 0.25)),
            v3_scale(view_dir, 0.35),
        ));
        Self {
            width,
            height,
            rgba,
            zbuf: vec![f32::INFINITY; pixel_count],
            focal: camera.focal_length(height),
            half_w: width as f32 * 0.5,
            half_h: height as f32 * 0.5,
            key_dir,
            fill_dir,
            view_dir,
            cull_backface: options.cull_backface,
            wireframe: options.wireframe,
        }
    }

    #[inline]
    fn to_screen(&self, v: ClipVertex) -> ScreenVertex {
        let inv_z = v.cam[2].recip();
        ScreenVertex {
            sx: self.half_w + v.cam[0] * inv_z * self.focal,
            sy: self.half_h - v.cam[1] * inv_z * self.focal,
            inv_z,
            normal: v.normal,
            color: v.color,
        }
    }

    fn rasterize_triangle(&mut self, v0: ScreenVertex, mut v1: ScreenVertex, mut v2: ScreenVertex) {
        let mut area = edge_fn(v0.sx, v0.sy, v1.sx, v1.sy, v2.sx, v2.sy);
        if area.abs() < 1e-4 {
            return;
        }
        if area < 0.0 {
            if self.cull_backface {
                return;
            }
            std::mem::swap(&mut v1, &mut v2);
            area = -area;
        }

        let min_x = v0.sx.min(v1.sx).min(v2.sx).floor().max(0.0) as i32;
        let max_x = v0
            .sx
            .max(v1.sx)
            .max(v2.sx)
            .ceil()
            .min((self.width - 1) as f32) as i32;
        let min_y = v0.sy.min(v1.sy).min(v2.sy).floor().max(0.0) as i32;
        let max_y = v0
            .sy
            .max(v1.sy)
            .max(v2.sy)
            .ceil()
            .min((self.height - 1) as f32) as i32;

        if min_x > max_x || min_y > max_y {
            return;
        }

        let inv_area = area.recip();
        let w = self.width;

        for py in min_y..=max_y {
            let fy = py as f32 + 0.5;
            let row = py as usize * w;
            for px in min_x..=max_x {
                let fx = px as f32 + 0.5;
                let w0 = edge_fn(v1.sx, v1.sy, v2.sx, v2.sy, fx, fy);
                if w0 < 0.0 {
                    continue;
                }
                let w1 = edge_fn(v2.sx, v2.sy, v0.sx, v0.sy, fx, fy);
                if w1 < 0.0 {
                    continue;
                }
                let w2 = edge_fn(v0.sx, v0.sy, v1.sx, v1.sy, fx, fy);
                if w2 < 0.0 {
                    continue;
                }

                let b0 = w0 * inv_area;
                let b1 = w1 * inv_area;
                let b2 = w2 * inv_area;

                let inv_z = b0 * v0.inv_z + b1 * v1.inv_z + b2 * v2.inv_z;
                if inv_z <= 0.0 {
                    continue;
                }
                let z = inv_z.recip();
                let idx = row + px as usize;
                if z >= self.zbuf[idx] {
                    continue;
                }
                self.zbuf[idx] = z;

                let mut n = v3_normalize([
                    b0 * v0.normal[0] + b1 * v1.normal[0] + b2 * v2.normal[0],
                    b0 * v0.normal[1] + b1 * v1.normal[1] + b2 * v2.normal[1],
                    b0 * v0.normal[2] + b1 * v1.normal[2] + b2 * v2.normal[2],
                ]);
                let mut ndotv = v3_dot(n, self.view_dir);
                if !self.cull_backface && ndotv < 0.0 {
                    n = v3_scale(n, -1.0);
                    ndotv = -ndotv;
                }

                let base = [
                    b0 * v0.color[0] + b1 * v1.color[0] + b2 * v2.color[0],
                    b0 * v0.color[1] + b1 * v1.color[1] + b2 * v2.color[1],
                    b0 * v0.color[2] + b1 * v1.color[2] + b2 * v2.color[2],
                ];

                let key = v3_dot(n, self.key_dir).max(0.0);
                let fill = v3_dot(n, self.fill_dir).max(0.0);
                let hemi = (n[1] * 0.5 + 0.5).clamp(0.0, 1.0);
                let amb_r = 0.16 + 0.14 * hemi;
                let amb_g = 0.17 + 0.16 * hemi;
                let amb_b = 0.20 + 0.18 * hemi;

                let rim_base = (1.0 - ndotv.clamp(0.0, 1.0)).clamp(0.0, 1.0);
                let rim = rim_base * rim_base * rim_base * 0.20;

                let lit_r =
                    (base[0] * (amb_r + key * 0.68 + fill * 0.20) + rim * 0.85).clamp(0.0, 1.0);
                let lit_g =
                    (base[1] * (amb_g + key * 0.66 + fill * 0.23) + rim * 0.92).clamp(0.0, 1.0);
                let lit_b = (base[2] * (amb_b + key * 0.63 + fill * 0.27) + rim).clamp(0.0, 1.0);

                let p_off = idx * 4;
                self.rgba[p_off] = (lit_r * 255.0 + 0.5) as u8;
                self.rgba[p_off + 1] = (lit_g * 255.0 + 0.5) as u8;
                self.rgba[p_off + 2] = (lit_b * 255.0 + 0.5) as u8;
                self.rgba[p_off + 3] = 255;
            }
        }

        if self.wireframe {
            let wire_color = [28u8, 34, 46];
            self.draw_line_screen(
                (v0.sx, v0.sy, v0.inv_z),
                (v1.sx, v1.sy, v1.inv_z),
                wire_color,
                0.75,
                0.996,
            );
            self.draw_line_screen(
                (v1.sx, v1.sy, v1.inv_z),
                (v2.sx, v2.sy, v2.inv_z),
                wire_color,
                0.75,
                0.996,
            );
            self.draw_line_screen(
                (v2.sx, v2.sy, v2.inv_z),
                (v0.sx, v0.sy, v0.inv_z),
                wire_color,
                0.75,
                0.996,
            );
        }
    }

    fn draw_line_3d(
        &mut self,
        a: [f32; 3],
        b: [f32; 3],
        basis: &([f32; 3], [f32; 3], [f32; 3], [f32; 3]),
        near: f32,
        color: [u8; 3],
        alpha: f32,
    ) {
        let (eye, right, up, forward) = *basis;
        let to_cam = |p: [f32; 3]| -> [f32; 3] {
            let rel = v3_sub(p, eye);
            [v3_dot(rel, right), v3_dot(rel, up), v3_dot(rel, forward)]
        };
        let mut ca = to_cam(a);
        let mut cb = to_cam(b);
        if ca[2] < near && cb[2] < near {
            return;
        }
        if ca[2] < near {
            let t = (near - ca[2]) / (cb[2] - ca[2]);
            ca = v3_lerp(ca, cb, t);
        } else if cb[2] < near {
            let t = (near - cb[2]) / (ca[2] - cb[2]);
            cb = v3_lerp(cb, ca, t);
        }
        let inv_za = ca[2].recip();
        let inv_zb = cb[2].recip();
        let sxa = self.half_w + ca[0] * inv_za * self.focal;
        let sya = self.half_h - ca[1] * inv_za * self.focal;
        let sxb = self.half_w + cb[0] * inv_zb * self.focal;
        let syb = self.half_h - cb[1] * inv_zb * self.focal;
        self.draw_line_screen((sxa, sya, inv_za), (sxb, syb, inv_zb), color, alpha, 0.999);
    }

    fn draw_line_screen(
        &mut self,
        a: (f32, f32, f32),
        b: (f32, f32, f32),
        color: [u8; 3],
        alpha: f32,
        z_bias: f32,
    ) {
        let dx = b.0 - a.0;
        let dy = b.1 - a.1;
        let steps = dx.abs().max(dy.abs()).ceil() as i32;
        if steps <= 0 || steps > (self.width + self.height) as i32 * 4 {
            return;
        }
        let inv_steps = (steps as f32).recip();
        let w = self.width as i32;
        let h = self.height as i32;
        let inv_alpha = 1.0 - alpha;

        for s in 0..=steps {
            let t = s as f32 * inv_steps;
            let px = (a.0 + dx * t).floor() as i32;
            let py = (a.1 + dy * t).floor() as i32;
            if px < 0 || py < 0 || px >= w || py >= h {
                continue;
            }
            let inv_z = a.2 + (b.2 - a.2) * t;
            if inv_z <= 0.0 {
                continue;
            }
            let z = inv_z.recip() * z_bias;
            let idx = py as usize * self.width + px as usize;
            if z < self.zbuf[idx] {
                let p_off = idx * 4;
                self.rgba[p_off] =
                    (f32::from(self.rgba[p_off]) * inv_alpha + f32::from(color[0]) * alpha) as u8;
                self.rgba[p_off + 1] = (f32::from(self.rgba[p_off + 1]) * inv_alpha
                    + f32::from(color[1]) * alpha) as u8;
                self.rgba[p_off + 2] = (f32::from(self.rgba[p_off + 2]) * inv_alpha
                    + f32::from(color[2]) * alpha) as u8;
            }
        }
    }
}

#[inline]
fn edge_fn(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (bx - ax) * (py - ay) - (by - ay) * (px - ax)
}

/// Clips a single triangle against `cam.z >= near`, returning 0, 3, or 4 vertices preserving winding.
fn clip_triangle_near(tri: [ClipVertex; 3], near: f32, out: &mut [ClipVertex; 4]) -> usize {
    let mut count = 0usize;
    for i in 0..3 {
        let curr = tri[i];
        let next = tri[(i + 1) % 3];
        let curr_in = curr.cam[2] >= near;
        let next_in = next.cam[2] >= near;

        if curr_in {
            out[count] = curr;
            count += 1;
        }
        if curr_in != next_in {
            let t = (near - curr.cam[2]) / (next.cam[2] - curr.cam[2]);
            out[count] = ClipVertex {
                cam: v3_lerp(curr.cam, next.cam, t),
                normal: v3_lerp(curr.normal, next.normal, t),
                color: v3_lerp(curr.color, next.color, t),
            };
            count += 1;
        }
    }
    count
}

impl Scene {
    /// Renders the scene into an RGBA8 byte buffer (`width * height * 4`).
    pub fn render_rgba(
        &self,
        width: usize,
        height: usize,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Vec<u8> {
        if width == 0 || height == 0 {
            return Vec::new();
        }
        let mut fb = Framebuffer::new(width, height, camera, options);
        let basis = camera.basis();
        let (eye, right, up, forward) = basis;
        let near = camera.near_plane();
        let mut clipped = [ClipVertex {
            cam: [0.0; 3],
            normal: [0.0; 3],
            color: [0.0; 3],
        }; 4];

        for sub in &self.submeshes {
            if !options.show_inactive && !sub.active {
                continue;
            }
            let mat_col = sub.color;
            let vert_colors = sub.colors.as_deref();
            for &[i0, i1, i2] in &sub.triangles {
                let idxs = [i0 as usize, i1 as usize, i2 as usize];
                let mut tri = [clipped[0]; 3];
                let mut any_in = false;
                for (k, vi) in idxs.into_iter().enumerate() {
                    let p = sub.positions[vi];
                    let rel = v3_sub(p, eye);
                    let cz = v3_dot(rel, forward);
                    if cz >= near {
                        any_in = true;
                    }
                    let col = match vert_colors {
                        Some(vc) => [
                            mat_col[0] * vc[vi][0],
                            mat_col[1] * vc[vi][1],
                            mat_col[2] * vc[vi][2],
                        ],
                        None => mat_col,
                    };
                    tri[k] = ClipVertex {
                        cam: [v3_dot(rel, right), v3_dot(rel, up), cz],
                        normal: sub.normals[vi],
                        color: col,
                    };
                }
                if !any_in {
                    continue;
                }
                if tri[0].cam[2] >= near && tri[1].cam[2] >= near && tri[2].cam[2] >= near {
                    let s0 = fb.to_screen(tri[0]);
                    let s1 = fb.to_screen(tri[1]);
                    let s2 = fb.to_screen(tri[2]);
                    fb.rasterize_triangle(s0, s1, s2);
                } else {
                    let n = clip_triangle_near(tri, near, &mut clipped);
                    if n >= 3 {
                        let s0 = fb.to_screen(clipped[0]);
                        let s1 = fb.to_screen(clipped[1]);
                        let s2 = fb.to_screen(clipped[2]);
                        fb.rasterize_triangle(s0, s1, s2);
                    }
                    if n == 4 {
                        let s0 = fb.to_screen(clipped[0]);
                        let s2 = fb.to_screen(clipped[2]);
                        let s3 = fb.to_screen(clipped[3]);
                        fb.rasterize_triangle(s0, s2, s3);
                    }
                }
            }
        }

        if options.show_grid {
            let cx = (self.aabb_min[0] + self.aabb_max[0]) * 0.5;
            let cz = (self.aabb_min[2] + self.aabb_max[2]) * 0.5;
            let y = self.aabb_min[1];
            let span = (self.aabb_max[0] - self.aabb_min[0])
                .max(self.aabb_max[2] - self.aabb_min[2])
                .max((self.aabb_max[1] - self.aabb_min[1]) * 0.65)
                .max(0.5);
            let half = span * 0.85;
            let divs = 10i32;
            let step = (half * 2.0) / divs as f32;
            for i in 0..=divs {
                let off = -half + step * i as f32;
                let is_center = i == divs / 2;
                let col = if is_center {
                    [110u8, 125, 148]
                } else {
                    [74u8, 84, 102]
                };
                let alpha = if is_center { 0.55 } else { 0.35 };
                fb.draw_line_3d(
                    [cx - half, y, cz + off],
                    [cx + half, y, cz + off],
                    &basis,
                    near,
                    col,
                    alpha,
                );
                fb.draw_line_3d(
                    [cx + off, y, cz - half],
                    [cx + off, y, cz + half],
                    &basis,
                    near,
                    col,
                    alpha,
                );
            }
        }

        fb.rgba
    }

    /// Renders the scene directly into an `egui::ColorImage`.
    pub fn render_color_image(
        &self,
        width: usize,
        height: usize,
        camera: &Camera,
        options: &RenderOptions,
    ) -> egui::ColorImage {
        let rgba = self.render_rgba(width, height, camera, options);
        egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba)
    }

    /// Renders the scene as PNG bytes (exactly what [`Scene::render_png`] writes to a file).
    pub fn render_png_bytes(
        &self,
        width: u32,
        height: u32,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Result<Vec<u8>> {
        if width == 0 || height == 0 {
            anyhow::bail!("preview PNG dimensions must be non-zero");
        }
        let rgba = self.render_rgba(width as usize, height as usize, camera, options);
        let img = image::RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| anyhow::anyhow!("rendered RGBA buffer size mismatch"))?;
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png)
            .map_err(|e| anyhow::anyhow!("cannot encode preview PNG: {}", e))?;
        Ok(out.into_inner())
    }

    /// Renders the scene and encodes it as a PNG file at `out`.
    pub fn render_png(
        &self,
        out: &Path,
        width: u32,
        height: u32,
        camera: &Camera,
        options: &RenderOptions,
    ) -> Result<()> {
        if width == 0 || height == 0 {
            anyhow::bail!("preview PNG dimensions must be non-zero");
        }
        let rgba = self.render_rgba(width as usize, height as usize, camera, options);
        let img = image::RgbaImage::from_raw(width, height, rgba)
            .ok_or_else(|| anyhow::anyhow!("rendered RGBA buffer size mismatch"))?;
        img.save_with_format(out, image::ImageFormat::Png)
            .map_err(|e| anyhow::anyhow!("cannot save preview PNG {}: {}", out.display(), e))
    }
}

/// Loads `bundle_path`, auto-frames the camera from its AABB, and writes a PNG snapshot to `out_path`.
pub fn render_file_to_png(
    bundle_path: &Path,
    out_path: &Path,
    width: u32,
    height: u32,
) -> Result<()> {
    let scene = load_scene_from_path(bundle_path)?;
    render_scene_to_png(&scene, out_path, width, height)
}

/// Loads the bundle in `bytes`, auto-frames the camera from its AABB, and writes a PNG snapshot.
pub fn render_bytes_to_png(
    bytes: &[u8],
    label: &str,
    out_path: &Path,
    width: u32,
    height: u32,
) -> Result<()> {
    let scene = load_scene_from_bytes(bytes, label)?;
    render_scene_to_png(&scene, out_path, width, height)
}

/// Writes a PNG snapshot of an already-loaded scene, the camera auto-framed on the scene's AABB.
pub fn render_scene_to_png(scene: &Scene, out_path: &Path, width: u32, height: u32) -> Result<()> {
    let camera = Camera::from_aabb(scene.aabb_min, scene.aabb_max);
    let options = RenderOptions::default();
    scene.render_png(out_path, width, height, &camera, &options)
}

/// The PNG bytes of a snapshot of an already-loaded scene (the same render, not written to a file).
pub fn render_scene_to_png_bytes(scene: &Scene, width: u32, height: u32) -> Result<Vec<u8>> {
    let camera = Camera::from_aabb(scene.aabb_min, scene.aabb_max);
    let options = RenderOptions::default();
    scene.render_png_bytes(width, height, &camera, &options)
}

// ---------------------------------------------------------------------------------------------------------------
// Interactive `egui` 3D preview window & standalone runner

enum LoadState {
    Idle,
    Loading {
        label: String,
        rx: mpsc::Receiver<std::result::Result<Scene, String>>,
    },
    Ready(Scene),
    Error(String),
}

/// Interactive pure-Rust 3D avatar preview window, usable either embedded in an `egui` immediate
/// viewport or as a standalone `eframe` application via [`run_standalone`].
pub struct PreviewWindow {
    open: bool,
    path: Option<PathBuf>,
    state: LoadState,
    camera: Camera,
    options: RenderOptions,
    texture: Option<egui::TextureHandle>,
    last_render_size: (usize, usize),
    dirty: bool,
    was_dragging: bool,
}

impl Default for PreviewWindow {
    fn default() -> Self {
        Self::new()
    }
}

impl PreviewWindow {
    pub fn new() -> Self {
        Self {
            open: false,
            path: None,
            state: LoadState::Idle,
            camera: Camera::default(),
            options: RenderOptions::default(),
            texture: None,
            last_render_size: (0, 0),
            dirty: true,
            was_dragging: false,
        }
    }

    /// Starts loading `path` in a background thread and opens the preview window.
    pub fn open(&mut self, path: PathBuf, ctx: &egui::Context) {
        let label = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let (tx, rx) = mpsc::channel();
        let bg_path = path.clone();
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let res = load_scene_from_path(&bg_path).map_err(|e| e.to_string());
            let _ = tx.send(res);
            repaint_ctx.request_repaint();
        });
        self.open = true;
        self.path = Some(path);
        self.state = LoadState::Loading { label, rx };
        self.texture = None;
        self.last_render_size = (0, 0);
        self.dirty = true;
        self.was_dragging = false;
        ctx.request_repaint();
    }

    #[allow(dead_code)]
    pub fn is_open(&self) -> bool {
        self.open
    }

    #[allow(dead_code)]
    pub fn close(&mut self) {
        self.open = false;
    }

    /// Shows an already-loaded scene at once, the camera framed on it (no background load).
    pub fn set_scene(&mut self, scene: Scene, label: &str) {
        self.open = true;
        self.path = Some(PathBuf::from(label));
        self.camera = Camera::from_aabb(scene.aabb_min, scene.aabb_max);
        self.state = LoadState::Ready(scene);
        self.texture = None;
        self.last_render_size = (0, 0);
        self.dirty = true;
        self.was_dragging = false;
    }

    pub fn title(&self) -> String {
        match &self.path {
            Some(p) => {
                let name = p
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| p.display().to_string());
                format!("3D Preview — {name}")
            }
            None => "3D Preview".to_string(),
        }
    }

    /// Renders this previewer as an `egui` immediate viewport window when open.
    pub fn show_viewport(&mut self, ctx: &egui::Context) {
        if !self.open {
            return;
        }
        let mut keep_open = true;
        let title = self.title();
        ctx.show_viewport_immediate(
            egui::ViewportId::from_hash_of("avatar_3d_preview"),
            egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([860.0, 740.0])
                .with_min_inner_size([440.0, 380.0]),
            |ctx, _class| {
                if ctx.input(|i| i.viewport().close_requested()) {
                    keep_open = false;
                }
                egui::CentralPanel::default().show(ctx, |ui| {
                    self.ui(ui);
                });
            },
        );
        if !keep_open {
            self.open = false;
        }
    }

    /// Draws the toolbar, interactive 3D viewport, and status bar inside `ui`.
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        self.poll_loader(ui.ctx());

        // Top toolbar.
        ui.horizontal_wrapped(|ui| {
            let ready = matches!(self.state, LoadState::Ready(_));
            ui.add_enabled_ui(ready, |ui| {
                if ui.button("Front").clicked() {
                    self.camera.set_preset(ViewPreset::Front);
                    self.dirty = true;
                }
                if ui.button("Back").clicked() {
                    self.camera.set_preset(ViewPreset::Back);
                    self.dirty = true;
                }
                if ui.button("Left").clicked() {
                    self.camera.set_preset(ViewPreset::Left);
                    self.dirty = true;
                }
                if ui.button("Right").clicked() {
                    self.camera.set_preset(ViewPreset::Right);
                    self.dirty = true;
                }
                if ui.button("Reset").clicked() {
                    if let LoadState::Ready(scene) = &self.state {
                        self.camera.reset_to_aabb(scene.aabb_min, scene.aabb_max);
                        self.dirty = true;
                    }
                }
                ui.separator();
                if ui
                    .checkbox(&mut self.options.wireframe, "Wireframe")
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .checkbox(&mut self.options.show_inactive, "Hidden")
                    .changed()
                {
                    self.dirty = true;
                }
                if ui
                    .checkbox(&mut self.options.cull_backface, "Cull back")
                    .changed()
                {
                    self.dirty = true;
                }
                if ui.checkbox(&mut self.options.show_grid, "Grid").changed() {
                    self.dirty = true;
                }
            });
        });
        ui.separator();

        // Reserve room at bottom for separator + status bar.
        let status_reserve = 28.0;
        let avail = ui.available_size();
        let canvas_size = egui::vec2(avail.x.max(64.0), (avail.y - status_reserve).max(64.0));

        match &self.state {
            LoadState::Idle => {
                ui.allocate_ui(canvas_size, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.weak("No bundle loaded.");
                    });
                });
            }
            LoadState::Loading { label, .. } => {
                let label = label.clone();
                ui.allocate_ui(canvas_size, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(format!("Loading {label}..."));
                        });
                    });
                });
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
            LoadState::Error(err) => {
                let err = err.clone();
                ui.allocate_ui(canvas_size, |ui| {
                    ui.centered_and_justified(|ui| {
                        ui.colored_label(
                            egui::Color32::from_rgb(230, 100, 100),
                            format!("Preview failed: {err}"),
                        );
                    });
                });
            }
            LoadState::Ready(_) => {
                let (rect, response) =
                    ui.allocate_exact_size(canvas_size, egui::Sense::click_and_drag());

                // Camera interactions.
                let shift = ui.input(|i| i.modifiers.shift);
                let left_drag = response.dragged_by(egui::PointerButton::Primary);
                let pan_drag = response.dragged_by(egui::PointerButton::Secondary)
                    || response.dragged_by(egui::PointerButton::Middle)
                    || (left_drag && shift);
                let orbit_drag = left_drag && !shift;
                let dragging = orbit_drag || pan_drag;

                if response.double_clicked() {
                    if let LoadState::Ready(scene) = &self.state {
                        self.camera.reset_to_aabb(scene.aabb_min, scene.aabb_max);
                        self.dirty = true;
                    }
                }
                let delta = response.drag_delta();
                if orbit_drag && delta != egui::Vec2::ZERO {
                    self.camera.orbit(delta.x, delta.y);
                    self.dirty = true;
                }
                if pan_drag && delta != egui::Vec2::ZERO {
                    self.camera.pan(delta.x, delta.y, rect.height());
                    self.dirty = true;
                }
                if response.hovered() {
                    let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll_y.abs() > 0.01 {
                        self.camera.zoom(scroll_y);
                        self.dirty = true;
                    }
                }

                // Transitioning out of drag triggers a crisp full-resolution re-render.
                if self.was_dragging && !dragging {
                    self.dirty = true;
                }
                self.was_dragging = dragging;

                let ppp = ui.ctx().pixels_per_point();
                let target_size =
                    compute_render_dimensions(rect.width() * ppp, rect.height() * ppp, dragging);

                if self.dirty || self.last_render_size != target_size || self.texture.is_none() {
                    if let LoadState::Ready(scene) = &self.state {
                        let image = scene.render_color_image(
                            target_size.0,
                            target_size.1,
                            &self.camera,
                            &self.options,
                        );
                        match &mut self.texture {
                            Some(tex) => tex.set(image, egui::TextureOptions::LINEAR),
                            None => {
                                self.texture = Some(ui.ctx().load_texture(
                                    "avatar_3d_preview_tex",
                                    image,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                        }
                        self.last_render_size = target_size;
                        self.dirty = false;
                    }
                }

                if let Some(tex) = &self.texture {
                    ui.painter().image(
                        tex.id(),
                        rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        egui::Color32::WHITE,
                    );
                }
            }
        }

        // Bottom status bar.
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            match &self.state {
                LoadState::Ready(scene) => {
                    let uv = if scene.unity_version.is_empty() {
                        "unknown"
                    } else {
                        &scene.unity_version
                    };
                    ui.label(format!(
                        "{}  |  Unity {}  |  {} meshes ({} active)  |  {} tris  |  {} verts",
                        scene.label,
                        uv,
                        scene.mesh_count,
                        scene.active_mesh_count,
                        scene.triangle_count,
                        scene.vertex_count
                    ));
                }
                LoadState::Loading { label, .. } => {
                    ui.label(format!("{label}  |  Loading..."));
                }
                LoadState::Error(_) => {
                    if let Some(p) = &self.path {
                        ui.label(p.display().to_string());
                    }
                }
                LoadState::Idle => {}
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak("Drag: Orbit | Right/Shift+Drag: Pan | Scroll: Zoom | Double-click: Reset");
            });
        });
    }

    fn poll_loader(&mut self, ctx: &egui::Context) {
        let received = match &self.state {
            LoadState::Loading { rx, .. } => match rx.try_recv() {
                Ok(res) => Some(res),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err("background loader stopped unexpectedly".to_string()))
                }
            },
            _ => None,
        };
        if let Some(res) = received {
            match res {
                Ok(scene) => {
                    self.camera = Camera::from_aabb(scene.aabb_min, scene.aabb_max);
                    self.state = LoadState::Ready(scene);
                    self.dirty = true;
                }
                Err(e) => {
                    self.state = LoadState::Error(e);
                }
            }
            ctx.request_repaint();
        }
    }
}

fn compute_render_dimensions(raw_w: f32, raw_h: f32, half_res: bool) -> (usize, usize) {
    let mut w = raw_w.max(MIN_RENDER_DIM as f32);
    let mut h = raw_h.max(MIN_RENDER_DIM as f32);
    let max_dim = MAX_RENDER_DIM as f32;
    if w > max_dim || h > max_dim {
        let scale = max_dim / w.max(h);
        w *= scale;
        h *= scale;
    }
    if half_res {
        w *= 0.5;
        h *= 0.5;
    }
    (
        (w.round() as usize).clamp(MIN_RENDER_DIM, MAX_RENDER_DIM),
        (h.round() as usize).clamp(MIN_RENDER_DIM, MAX_RENDER_DIM),
    )
}

struct StandalonePreviewApp {
    window: PreviewWindow,
}

impl eframe::App for StandalonePreviewApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        egui::CentralPanel::default().show(ctx, |ui| {
            self.window.ui(ui);
        });
    }
}

/// Launches a standalone native `eframe` window to interactively preview `path`.
pub fn run_standalone(path: PathBuf) -> Result<()> {
    let title_name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string());
    let title = format!("Avatar Preview — {title_name}");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 760.0])
            .with_min_inner_size([480.0, 400.0]),
        ..Default::default()
    };
    eframe::run_native(
        &title,
        options,
        Box::new(move |cc| {
            let mut window = PreviewWindow::new();
            window.open(path, &cc.egui_ctx);
            Ok(Box::new(StandalonePreviewApp { window }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("cannot start preview window: {}", e))
}

/// Opens an interactive window on an already-loaded scene, and returns when it is closed.
///
/// The window system wants the main thread, so a caller that has already parsed the bundle
/// (rather than giving a path to [`run_standalone`]) runs this on it.
pub fn run_scene(scene: Scene, label: &str) -> Result<()> {
    let title = format!("Avatar Preview — {label}");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([900.0, 760.0])
            .with_min_inner_size([480.0, 400.0]),
        ..Default::default()
    };
    let label = label.to_owned();
    eframe::run_native(
        &title,
        options,
        Box::new(move |_cc| {
            let mut window = PreviewWindow::new();
            window.set_scene(scene, &label);
            Ok(Box::new(StandalonePreviewApp { window }))
        }),
    )
    .map_err(|e| anyhow::anyhow!("cannot start preview window: {}", e))
}

// ---------------------------------------------------------------------------------------------------------------
// Tests

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn f16_decoding_covers_normals_subnormals_and_inf_nan() {
        assert_eq!(f16_to_f32(0x0000), 0.0);
        assert_eq!(f16_to_f32(0x8000).to_bits(), (-0.0f32).to_bits());
        assert_eq!(f16_to_f32(0x3c00), 1.0);
        assert_eq!(f16_to_f32(0xbc00), -1.0);
        assert_eq!(f16_to_f32(0x3800), 0.5);
        // Smallest positive subnormal: 2^-24
        assert!((f16_to_f32(0x0001) - 2.0f32.powi(-24)).abs() < 1e-12);
        // Largest positive subnormal: 1023 * 2^-24
        assert!((f16_to_f32(0x03ff) - 1023.0 * 2.0f32.powi(-24)).abs() < 1e-10);
        // Infinity & NaN guards (no panic, valid IEEE 754 results, finite_or_zero sanitizes them)
        assert!(f16_to_f32(0x7c00).is_infinite() && f16_to_f32(0x7c00).is_sign_positive());
        assert!(f16_to_f32(0xfc00).is_infinite() && f16_to_f32(0xfc00).is_sign_negative());
        assert!(f16_to_f32(0x7e00).is_nan());
        assert_eq!(finite_or_zero(f16_to_f32(0x7c00)), 0.0);
        assert_eq!(finite_or_zero(f16_to_f32(0x7e00)), 0.0);
    }

    #[test]
    fn unity_left_handed_projection_is_upright_and_unmirrored() {
        let cam = Camera {
            target: [0.0, 0.0, 0.0],
            distance: 3.0,
            yaw: 0.0,
            pitch: 0.0,
            fov_y_deg: 45.0,
        };
        let eye = cam.eye();
        assert!((eye[0]).abs() < 1e-5);
        assert!((eye[1]).abs() < 1e-5);
        assert!((eye[2] - 3.0).abs() < 1e-5);

        let w = 200usize;
        let h = 200usize;

        // Point at (-1, 0, 0) (avatar's right side) projects to the RIGHT of center (x > width/2).
        let p_right = cam.project_point([-1.0, 0.0, 0.0], w, h).unwrap();
        assert!(
            p_right[0] > w as f32 * 0.5,
            "expected (-1,0,0) right of center, got x={}",
            p_right[0]
        );
        assert!((p_right[1] - h as f32 * 0.5).abs() < 1e-3);

        // Point at (0, +1, 0) projects ABOVE center (y < height/2).
        let p_up = cam.project_point([0.0, 1.0, 0.0], w, h).unwrap();
        assert!(
            p_up[1] < h as f32 * 0.5,
            "expected (0,1,0) above center, got y={}",
            p_up[1]
        );
        assert!((p_up[0] - w as f32 * 0.5).abs() < 1e-3);

        // Point behind the camera is clipped out.
        assert!(cam.project_point([0.0, 0.0, 5.0], w, h).is_none());
    }

    #[test]
    fn camera_auto_frame_orbit_pan_zoom_and_reset() {
        let min = [-0.5, 0.0, -0.3];
        let max = [0.5, 1.8, 0.3];
        let mut cam = Camera::from_aabb(min, max);
        assert!((cam.target[0]).abs() < 1e-5);
        assert!((cam.target[1] - 0.9).abs() < 1e-5);
        assert!((cam.target[2]).abs() < 1e-5);
        assert!(cam.distance > 1.5);

        let initial = cam.clone();
        cam.orbit(100.0, 50.0);
        assert!(cam.yaw > initial.yaw);
        assert!(cam.pitch > initial.pitch);

        // Pitch clamps safely below vertical pole.
        cam.orbit(0.0, 10_000.0);
        assert!(cam.pitch < PI * 0.5);

        let before_pan = cam.target;
        cam.pan(40.0, -20.0, 400.0);
        assert_ne!(cam.target, before_pan);

        let before_zoom = cam.distance;
        cam.zoom(120.0);
        assert!(cam.distance < before_zoom);

        cam.set_preset(ViewPreset::Back);
        assert!((cam.yaw - PI).abs() < 1e-5);

        cam.reset_to_aabb(min, max);
        assert_eq!(cam, initial);
    }
    /// A lit coral quad facing the camera, with no bundle behind it: the rasteriser's own test (the
    /// synthetic bundle the renderer used to prove itself on was written through the value-tree writer
    /// this crate no longer has).
    fn quad_scene() -> Scene {
        Scene {
            label: "synthetic.vrca".into(),
            unity_version: "2022.3.22f1".into(),
            mesh_count: 1,
            active_mesh_count: 1,
            vertex_count: 4,
            triangle_count: 2,
            aabb_min: [-0.6, 0.4, 0.0],
            aabb_max: [0.6, 1.6, 0.0],
            submeshes: vec![RenderSubMesh {
                name: "BodyQuad".into(),
                active: true,
                color: [0.95, 0.35, 0.25],
                positions: vec![
                    [-0.6, 0.4, 0.0],
                    [0.6, 0.4, 0.0],
                    [0.6, 1.6, 0.0],
                    [-0.6, 1.6, 0.0],
                ],
                normals: vec![[0.0, 0.0, 1.0]; 4],
                colors: None,
                triangles: vec![[3, 0, 1], [3, 1, 2]],
            }],
        }
    }

    #[test]
    fn end_to_end_quad_renders_and_writes_a_png() {
        let scene = quad_scene();
        let cam = Camera::from_aabb(scene.aabb_min, scene.aabb_max);
        let opts = RenderOptions {
            show_grid: false,
            ..Default::default()
        };
        let w = 160usize;
        let h = 160usize;
        let rgba = scene.render_rgba(w, h, &cam, &opts);
        assert_eq!(rgba.len(), w * h * 4);

        // The center pixel is clearly lit coral, not the dark slate background.
        let center = (h / 2 * w + w / 2) * 4;
        let (r, g, b, a) = (
            rgba[center],
            rgba[center + 1],
            rgba[center + 2],
            rgba[center + 3],
        );
        assert_eq!(a, 255);
        assert!(
            r > 120 && r > g + 30 && r > b + 30,
            "expected lit coral center pixel, got rgba=({r},{g},{b},{a})"
        );

        // The corner stays the dark slate background.
        assert!(rgba[0] < 60 && rgba[1] < 60 && rgba[2] < 70);

        // The PNG is a PNG, with the dimensions asked for.
        let png_path = std::env::temp_dir().join(format!(
            "vrchat-toolkit-viewer-test-{}.png",
            std::process::id()
        ));
        scene.render_png(&png_path, 128, 128, &cam, &opts).unwrap();
        let png_bytes = std::fs::read(&png_path).unwrap();
        let _ = std::fs::remove_file(&png_path);
        assert!(png_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let reader = png::Decoder::new(std::io::Cursor::new(&png_bytes))
            .read_info()
            .unwrap();
        assert_eq!((reader.info().width, reader.info().height), (128, 128));
    }
}
