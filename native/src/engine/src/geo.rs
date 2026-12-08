//! Bedrock geometry (`*.geo.json`) as TACZ bakes it: bones become parts placed in texels with
//! y pointing down (`BedrockModel.convertPivot`), cubes become six quads (`BedrockCubeBox`,
//! `BedrockCubePerFace`), and poly meshes (the mesh loader the pack depends on) become quads in the
//! bone's frame. Texture coordinates are 0..1 over the whole texture.

use crate::json::Json;
use crate::mat::{q_euler, Mat4, V3f};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    /// In texels, in the bone's frame.
    pub pos: V3f,
    pub uv: [f32; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub v: [Vertex; 4],
    pub normal: V3f,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// Where the bone sits in its parent, in texels (`BedrockPart.x/y/z`).
    pub pos: V3f,
    /// Its rest rotation in radians, applied Z, then Y, then X.
    pub rot: V3f,
    pub faces: Vec<Face>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geo {
    pub bones: Vec<Bone>,
    pub roots: Vec<usize>,
    pub texture_size: [f32; 2],
}

impl Geo {
    pub fn find(&self, name: &str) -> Option<usize> {
        self.bones.iter().position(|b| b.name == name)
    }

    /// The bones from a root down to `name`, root first (`BedrockModel.getPath`).
    pub fn path(&self, name: &str) -> Option<Vec<usize>> {
        let mut at = self.find(name)?;
        let mut path = vec![at];
        while let Some(p) = self.bones[at].parent {
            path.push(p);
            at = p;
        }
        path.reverse();
        Some(path)
    }

    /// Every face of the model.
    pub fn face_count(&self) -> usize {
        self.bones.iter().map(|b| b.faces.len()).sum()
    }

    pub fn parse(json: &Json) -> Result<Geo, String> {
        let geometry = json.get("minecraft:geometry").arr().first().ok_or("no minecraft:geometry")?;
        let desc = geometry.get("description");
        let tex = [desc.get("texture_width").f64_or(16.0) as f32, desc.get("texture_height").f64_or(16.0) as f32];
        let raw = geometry.get("bones").arr();
        let mut names: Vec<&str> = Vec::with_capacity(raw.len());
        let mut pivots: Vec<V3f> = Vec::with_capacity(raw.len());
        for b in raw {
            names.push(b.get("name").str().unwrap_or(""));
            pivots.push(v3(b.get("pivot")));
        }
        let index_of = |name: &str| names.iter().position(|n| *n == name);
        let mut bones: Vec<Bone> = Vec::with_capacity(raw.len());
        for (i, b) in raw.iter().enumerate() {
            let parent = b.get("parent").str().and_then(index_of).filter(|p| *p != i);
            let pivot = pivots[i];
            let pos = match parent {
                Some(p) => [pivot[0] - pivots[p][0], pivots[p][1] - pivot[1], pivot[2] - pivots[p][2]],
                None => [pivot[0], 24.0 - pivot[1], pivot[2]],
            };
            let r = v3(b.get("rotation"));
            let bone_mirror = b.get("mirror").bool_or(false);
            let mut faces = Vec::new();
            for cube in b.get("cubes").arr() {
                cube_faces(cube, pivot, bone_mirror, tex, &mut faces);
            }
            let mesh = b.get("poly_mesh");
            if !mesh.is_null() {
                poly_mesh_faces(mesh, pivot, tex, &mut faces);
            }
            bones.push(Bone { name: names[i].to_owned(), parent, children: Vec::new(), pos, rot: [r[0].to_radians(), r[1].to_radians(), r[2].to_radians()], faces });
        }
        let mut roots = Vec::new();
        for i in 0..bones.len() {
            match bones[i].parent {
                Some(p) => bones[p].children.push(i),
                None => roots.push(i),
            }
        }
        // A parent cycle would leave bones unreachable; they just won't draw.
        Ok(Geo { bones, roots, texture_size: tex })
    }
}

fn v3(j: &Json) -> V3f {
    j.vec3().map(|v| v.map(|x| x as f32)).unwrap_or([0.0; 3])
}

fn v2(j: &Json) -> [f32; 2] {
    let a = j.arr();
    [a.first().and_then(Json::f64).unwrap_or(0.0) as f32, a.get(1).and_then(Json::f64).unwrap_or(0.0) as f32]
}

/// TACZ's direction normals, by face: down, up, west, north, east, south.
const DOWN: V3f = [0.0, -1.0, 0.0];
const UP: V3f = [0.0, 1.0, 0.0];
const WEST: V3f = [-1.0, 0.0, 0.0];
const NORTH: V3f = [0.0, 0.0, -1.0];
const EAST: V3f = [1.0, 0.0, 0.0];
const SOUTH: V3f = [0.0, 0.0, 1.0];

fn cube_faces(cube: &Json, bone_pivot: V3f, bone_mirror: bool, tex: [f32; 2], out: &mut Vec<Face>) {
    let origin = v3(cube.get("origin"));
    let size = v3(cube.get("size"));
    let inflate = cube.get("inflate").f64_or(0.0) as f32;
    let mirror = cube.get("mirror").bool_or(bone_mirror);
    let rotation = cube.get("rotation");
    // Where the box starts, in the bone's frame or, for a turned cube, in the frame of its pivot.
    let (base, transform) = if rotation.is_null() {
        ([origin[0] - bone_pivot[0], bone_pivot[1] - origin[1] - size[1], origin[2] - bone_pivot[2]], None)
    } else {
        let cp = v3(cube.get("pivot"));
        let r = v3(rotation);
        let mut m = Mat4::IDENTITY;
        m.translate([cp[0] - bone_pivot[0], bone_pivot[1] - cp[1], cp[2] - bone_pivot[2]]);
        // TACZ turns Z, then Y, then X with the cube's own degrees.
        m.rotate(q_euler(r[0].to_radians(), r[1].to_radians(), r[2].to_radians()));
        ([origin[0] - cp[0], cp[1] - origin[1] - size[1], origin[2] - cp[2]], Some(m))
    };
    let (x0, y0, z0) = (base[0] - inflate, base[1] - inflate, base[2] - inflate);
    let (mut x1, y1, z1) = (base[0] + size[0] + inflate, base[1] + size[1] + inflate, base[2] + size[2] + inflate);
    let mut x0 = x0;
    if mirror {
        std::mem::swap(&mut x0, &mut x1);
    }
    let c = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    // (corners, uv rectangle, normal) per face, in TACZ's order of corners.
    let uv = cube.get("uv");
    let rects: [(usize, [usize; 4], V3f, Option<[f32; 4]>); 6] = if uv.arr().is_empty() && !uv.obj().is_empty() {
        let face = |name: &str| -> Option<[f32; 4]> {
            let f = uv.get(name);
            if f.is_null() {
                return None;
            }
            let p = v2(f.get("uv"));
            let s = v2(f.get("uv_size"));
            Some([p[0], p[1], p[0] + s[0], p[1] + s[1]])
        };
        [
            (0, [5, 4, 0, 1], DOWN, face("down")),
            (1, [2, 3, 7, 6], UP, face("up")),
            (2, [0, 4, 7, 3], WEST, face("west")),
            (3, [1, 0, 3, 2], NORTH, face("north")),
            (4, [5, 1, 2, 6], EAST, face("east")),
            (5, [4, 5, 6, 7], SOUTH, face("south")),
        ]
    } else {
        let [u, v] = v2(uv);
        // Box UV packs the faces from the size truncated to whole texels.
        let (dx, dy, dz) = (size[0].trunc(), size[1].trunc(), size[2].trunc());
        let p1 = u + dz;
        let p2 = u + dz + dx;
        let p3 = u + dz + dx + dx;
        let p4 = u + dz + dx + dz;
        let p5 = u + dz + dx + dz + dx;
        let p6 = v + dz;
        let p7 = v + dz + dy;
        let p8 = v;
        let p9 = u;
        [
            (0, [5, 4, 0, 1], DOWN, Some([p1, p8, p2, p6])),
            (1, [2, 3, 7, 6], UP, Some([p2, p6, p3, p8])),
            (2, [0, 4, 7, 3], WEST, Some([p9, p6, p1, p7])),
            (3, [1, 0, 3, 2], NORTH, Some([p1, p6, p2, p7])),
            (4, [5, 1, 2, 6], EAST, Some([p2, p6, p4, p7])),
            (5, [4, 5, 6, 7], SOUTH, Some([p4, p6, p5, p7])),
        ]
    };
    for (_, corners, normal, rect) in rects {
        let Some([u1, v1, u2, v2]) = rect else { continue };
        let (u1, v1, u2, v2) = (u1 / tex[0], v1 / tex[1], u2 / tex[0], v2 / tex[1]);
        let uvs = [[u2, v1], [u1, v1], [u1, v2], [u2, v2]];
        let mut verts = [0usize, 1, 2, 3].map(|k| Vertex { pos: c[corners[k]], uv: uvs[k] });
        let mut n = normal;
        if mirror {
            verts.reverse();
            n[0] = -n[0];
        }
        if let Some(m) = &transform {
            for v in verts.iter_mut() {
                v.pos = m.point(v.pos);
            }
            n = m.direction(n);
        }
        out.push(Face { v: verts, normal: n });
    }
}

fn poly_mesh_faces(mesh: &Json, pivot: V3f, tex: [f32; 2], out: &mut Vec<Face>) {
    let normalized = mesh.get("normalized_uvs").bool_or(false);
    let positions: Vec<V3f> = mesh.get("positions").arr().iter().map(v3).collect();
    let normals: Vec<V3f> = mesh.get("normals").arr().iter().map(v3).collect();
    let uvs: Vec<[f32; 2]> = mesh.get("uvs").arr().iter().map(v2).collect();
    let vertex = |p: usize, t: usize| -> Option<Vertex> {
        let pos = positions.get(p)?;
        let mut uv = uvs.get(t).copied().unwrap_or([0.0, 0.0]);
        if !normalized {
            uv = [uv[0] / tex[0], uv[1] / tex[1]];
        }
        Some(Vertex { pos: [pos[0] - pivot[0], -(pos[1] - pivot[1]), pos[2] - pivot[2]], uv: [uv[0], 1.0 - uv[1]] })
    };
    let polys = mesh.get("polys");
    let mut push = |corners: &[(usize, usize, usize)]| {
        let verts: Vec<Vertex> = corners.iter().filter_map(|&(p, _, t)| vertex(p, t)).collect();
        if verts.len() < 3 {
            return;
        }
        // The file's normals point out of the face; flip y with the positions.
        let mut n = [0.0f32; 3];
        for &(_, ni, _) in corners {
            if let Some(v) = normals.get(ni) {
                n = [n[0] + v[0], n[1] - v[1], n[2] + v[2]];
            }
        }
        let n = normalize_or(n, || cross_normal(&verts));
        let quad = match verts.len() {
            3 => [verts[0], verts[1], verts[2], verts[2]],
            _ => [verts[0], verts[1], verts[2], verts[3]],
        };
        out.push(Face { v: quad, normal: n });
        // A polygon of more corners is a fan.
        for k in 3..verts.len().saturating_sub(1) {
            let tri = [verts[0], verts[k], verts[k + 1], verts[k + 1]];
            out.push(Face { v: tri, normal: n });
        }
    };
    match polys {
        Json::Str(mode) => {
            let stride = if mode == "tri_list" { 3 } else { 4 };
            let mut i = 0;
            while i + stride <= positions.len() {
                let corners: Vec<(usize, usize, usize)> = (i..i + stride).map(|k| (k, k, k)).collect();
                push(&corners);
                i += stride;
            }
        }
        _ => {
            for poly in polys.arr() {
                let corners: Vec<(usize, usize, usize)> = poly
                    .arr()
                    .iter()
                    .map(|c| {
                        let a = c.arr();
                        let at = |k: usize| a.get(k).and_then(Json::f64).unwrap_or(0.0) as usize;
                        (at(0), at(1), at(2))
                    })
                    .collect();
                // An exported triangle repeats its first corner as the fourth.
                let corners = if corners.len() == 4 && corners[3].0 == corners[0].0 { corners[..3].to_vec() } else { corners };
                push(&corners);
            }
        }
    }
}

fn normalize_or(n: V3f, fallback: impl FnOnce() -> V3f) -> V3f {
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l < 1e-6 {
        return fallback();
    }
    [n[0] / l, n[1] / l, n[2] / l]
}

fn cross_normal(v: &[Vertex]) -> V3f {
    let (a, b, c) = (v[0].pos, v[1].pos, v[2].pos);
    let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let w = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    normalize_or([u[1] * w[2] - u[2] * w[1], u[2] * w[0] - u[0] * w[2], u[0] * w[1] - u[1] * w[0]], || [0.0, 1.0, 0.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"format_version":"1.12.0","minecraft:geometry":[{"description":{"texture_width":64,"texture_height":32},
      "bones":[
        {"name":"root","pivot":[0,8,0]},
        {"name":"arm","parent":"root","pivot":[2,6,1],"rotation":[90,0,0],
         "cubes":[{"origin":[0,0,0],"size":[4,12,4],"uv":[0,0]}]},
        {"name":"mesh","parent":"root","pivot":[0,8,0],
         "poly_mesh":{"normalized_uvs":true,"positions":[[0,8,0],[1,8,0],[1,9,0]],"normals":[[0,0,1]],"uvs":[[0,0],[1,0],[1,1]],
           "polys":[[[0,0,0],[1,0,1],[2,0,2],[0,0,0]]]}}]}]}"#;

    #[test]
    fn bones_are_placed_as_tacz_places_them() {
        let g = Geo::parse(&Json::parse(SAMPLE).unwrap()).unwrap();
        assert_eq!(g.roots, vec![0]);
        assert_eq!(g.bones[0].pos, [0.0, 16.0, 0.0]);
        assert_eq!(g.bones[1].pos, [2.0, 2.0, 1.0]);
        assert!((g.bones[1].rot[0] - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        assert_eq!(g.path("arm"), Some(vec![0, 1]));
    }

    #[test]
    fn a_box_cube_has_six_faces_with_box_uv() {
        let g = Geo::parse(&Json::parse(SAMPLE).unwrap()).unwrap();
        let arm = &g.bones[1];
        assert_eq!(arm.faces.len(), 6);
        // North face: u from dz to dz+dx (4..8 of 64), v from dz to dz+dy (4..16 of 32).
        let north = arm.faces.iter().find(|f| f.normal == NORTH).unwrap();
        let us: Vec<f32> = north.v.iter().map(|v| v.uv[0]).collect();
        assert!(us.contains(&(4.0 / 64.0)) && us.contains(&(8.0 / 64.0)));
        // The box spans x 0-2 .. 4-2 and y 6-0-12 .. 6-0 in the bone's frame.
        let xs: Vec<f32> = north.v.iter().map(|v| v.pos[0]).collect();
        assert!(xs.contains(&-2.0) && xs.contains(&2.0));
        let ys: Vec<f32> = north.v.iter().map(|v| v.pos[1]).collect();
        assert!(ys.contains(&-6.0) && ys.contains(&6.0));
    }

    #[test]
    fn a_poly_mesh_triangle_is_relative_to_the_pivot_with_y_down() {
        let g = Geo::parse(&Json::parse(SAMPLE).unwrap()).unwrap();
        let f = &g.bones[2].faces[0];
        assert_eq!(f.v[0].pos, [0.0, 0.0, 0.0]);
        assert_eq!(f.v[2].pos, [1.0, -1.0, 0.0]);
        assert_eq!(f.v[2], f.v[3]);
        assert_eq!(f.v[0].uv, [0.0, 1.0]);
        assert_eq!(f.normal, [0.0, 0.0, 1.0]);
    }
}

#[cfg(test)]
mod pack_tests {
    use super::*;

    #[test]
    fn every_pack_model_parses() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../unpacked/assets/elitex/custom/elitex_quality_guns/assets/elitex/geo_models/gun");
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut n = 0;
        for e in entries.flatten() {
            if e.path().extension().is_none_or(|x| x != "json") {
                continue;
            }
            let text = std::fs::read_to_string(e.path()).unwrap();
            let g = Geo::parse(&Json::parse(&text).unwrap()).unwrap_or_else(|err| panic!("{:?}: {err}", e.path()));
            assert!(g.face_count() > 0, "{:?}", e.path());
            assert!(g.find("idle_view").is_some(), "{:?} has no idle_view", e.path());
            n += 1;
        }
        assert!(n >= 40, "{n}");
    }
}
