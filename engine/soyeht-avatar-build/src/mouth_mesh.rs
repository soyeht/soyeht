//! The mouth model: the nine drawings of the mouth as nine meshes with one vertex list and one
//! triangulation, each drawing's vertices placed on the lips that are drawn in it (the lip
//! contours the landmark model finds), so the geometry can be mixed between drawings and each
//! drawing's picture follows. Three parts: the skin around the lips, the ring of the lips, and
//! the inside of the mouth (teeth and tongue).
//!
//! The method is the lab's (`rig/author/mouthmesh.py`, Apache-2.0, the same authors), with the
//! constants of its first avatar written as shares of the mouth.

use crate::error::{Error, Result};
use crate::geometry::Ellipse;
use crate::landmarks::{LIPS_IN, LIPS_OUT, Landmarks};
use soyeht_avatar::{MeshPart, PartKind, Shape, ShapeMesh};

/// Points on each contour of the lips.
const N: usize = 20;
/// The skin's rings, from the outer lip contour (0) to the boundary of the morph (1).
const SKIN_ROWS: [f64; 4] = [0.0, 0.3, 0.62, 1.0];
/// The lip rings, from the outer contour (0) to the inner one (1).
const LIP_ROWS: [f64; 4] = [0.0, 0.34, 0.67, 1.0];
/// The inner rings: the inner contour (1) and half way to its centre.
const INNER_ROWS: [f64; 2] = [1.0, 0.5];
/// One more ring outside the boundary, fully clear: the morph fades into the face.
const FEATHER: f64 = 0.2;
/// The O and U drawings are small round pouts; shown wider they read as a mouth and not as a
/// duck's bill. A screen-space widening of the drawn lips (the picture still comes from the
/// untouched drawing): the lab's.
const WIDEN: [(Shape, [f64; 2]); 2] = [(Shape::O, [1.35, 1.08]), (Shape::U, [1.3, 1.02])];

type Point = [f64; 2];

/// The lip contours of one drawing, `N` points each.
#[derive(Debug, Clone)]
pub(crate) struct Lips {
    pub outer: Vec<Point>,
    pub inner: Vec<Point>,
}

impl Lips {
    pub(crate) fn of(landmarks: &Landmarks) -> Self {
        Self {
            outer: landmarks.pick(&LIPS_OUT),
            inner: landmarks.pick(&LIPS_IN),
        }
    }
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
}

fn mean(points: &[Point]) -> Point {
    let n = points.len() as f64;
    [
        points.iter().map(|p| p[0]).sum::<f64>() / n,
        points.iter().map(|p| p[1]).sum::<f64>() / n,
    ]
}

/// The value at `x` of the polyline through `xs` and `ys`, the end values held outside it. The
/// points are taken in the order of `xs` rising, whatever order they come in.
fn interpolate(x: f64, xs: &[f64], ys: &[f64]) -> f64 {
    let mut pairs: Vec<(f64, f64)> = xs.iter().copied().zip(ys.iter().copied()).collect();
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (Some(first), Some(last)) = (pairs.first(), pairs.last()) else {
        return 0.0;
    };
    if x <= first.0 {
        return first.1;
    }
    if x >= last.0 {
        return last.1;
    }
    for pair in pairs.windows(2) {
        let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
        if x <= x1 {
            return if x1 > x0 {
                y0 + (y1 - y0) * (x - x0) / (x1 - x0)
            } else {
                y0
            };
        }
    }
    last.1
}

/// A closed mouth has no aperture: the inner contour lies on the line of the mouth, the mean of
/// the upper and the lower inner points in each column.
fn collapse(inner: &[Point]) -> Vec<Point> {
    let lower = &inner[..=N / 2];
    let upper: Vec<Point> = inner[N / 2..]
        .iter()
        .chain(std::iter::once(&inner[0]))
        .copied()
        .collect();
    let (ux, uy): (Vec<f64>, Vec<f64>) = upper.iter().map(|p| (p[0], p[1])).unzip();
    let xs: Vec<f64> = lower.iter().map(|p| p[0]).collect();
    let line: Vec<f64> = lower
        .iter()
        .map(|p| (p[1] + interpolate(p[0], &ux, &uy)) / 2.0)
        .collect();
    let mut out = inner.to_vec();
    for (k, point) in out.iter_mut().enumerate().take(N / 2 + 1) {
        *point = [xs[k], line[k]];
    }
    for point in out.iter_mut().skip(N / 2 + 1) {
        point[1] = interpolate(point[0], &xs, &line);
    }
    out
}

/// The point of the boundary ellipse on the ray from `from` at angle `angle`.
fn ray_hit(from: Point, angle: f64, ellipse: Ellipse) -> Point {
    let (dx, dy) = (angle.cos(), angle.sin());
    let (ox, oy) = (from[0] - ellipse.cx, from[1] - ellipse.cy);
    let (a, b) = (ellipse.rx, ellipse.ry);
    let quadratic = (dx / a).powi(2) + (dy / b).powi(2);
    let linear = 2.0 * (ox * dx / (a * a) + oy * dy / (b * b));
    let constant = (ox / a).powi(2) + (oy / b).powi(2) - 1.0;
    let t = (-linear
        + (linear * linear - 4.0 * quadratic * constant)
            .max(0.0)
            .sqrt())
        / (2.0 * quadratic);
    [from[0] + dx * t, from[1] + dy * t]
}

/// The triangles of the three parts and the vertex of each ring, which do not depend on the
/// drawing.
struct Topology {
    skin: Vec<[usize; 3]>,
    lips: Vec<[usize; 3]>,
    inner: Vec<[usize; 3]>,
    feather: Vec<usize>,
}

/// The vertices of the nine meshes, `verts[shape][vertex]`, and the shared triangulation.
struct Layout {
    verts: Vec<Vec<Point>>,
    topology: Topology,
}

/// The vertices being laid out: one list of positions per drawing, grown together so that a
/// vertex has the same index in all nine.
struct Builder {
    verts: Vec<Vec<Point>>,
}

impl Builder {
    fn add(&mut self, position: &dyn Fn(usize) -> Point) -> usize {
        let index = self.verts.first().map_or(0, Vec::len);
        for (shape, list) in self.verts.iter_mut().enumerate() {
            list.push(position(shape));
        }
        index
    }

    /// One ring of `N` vertices for each of `rows`.
    fn rings(&mut self, rows: &[f64], at: &dyn Fn(usize, usize, f64) -> Point) -> Vec<Vec<usize>> {
        rows.iter()
            .map(|t| {
                (0..N)
                    .map(|k| self.add(&|shape| at(shape, k, *t)))
                    .collect()
            })
            .collect()
    }
}

fn strip(a: &[usize], b: &[usize], out: &mut Vec<[usize; 3]>) {
    for k in 0..N {
        let k1 = (k + 1) % N;
        out.push([a[k], a[k1], b[k]]);
        out.push([a[k1], b[k1], b[k]]);
    }
}

fn layout(lips: &[Lips], boundary: &[Point], centre: Point) -> Layout {
    let mut b = Builder {
        verts: vec![Vec::new(); lips.len()],
    };
    let outer = |s: usize, k: usize| lips[s].outer[k];
    let inner = |s: usize, k: usize| lips[s].inner[k];
    let skin = b.rings(&SKIN_ROWS, &|s, k, t| lerp(outer(s, k), boundary[k], t));
    let feather: Vec<usize> = (0..N)
        .map(|k| {
            b.add(&|_| {
                let e = boundary[k];
                [
                    e[0] + FEATHER * (e[0] - centre[0]),
                    e[1] + FEATHER * (e[1] - centre[1]),
                ]
            })
        })
        .collect();
    let lip_rings = b.rings(&LIP_ROWS, &|s, k, t| lerp(outer(s, k), inner(s, k), t));
    let inner_rings = b.rings(&INNER_ROWS, &|s, k, t| {
        lerp(mean(&lips[s].inner), inner(s, k), t)
    });
    let middle = b.add(&|s| mean(&lips[s].inner));
    let (mut skin_t, mut lips_t, mut inner_t) = (Vec::new(), Vec::new(), Vec::new());
    for pair in skin.windows(2) {
        strip(&pair[0], &pair[1], &mut skin_t);
    }
    if let Some(last) = skin.last() {
        strip(last, &feather, &mut skin_t);
    }
    for pair in lip_rings.windows(2) {
        strip(&pair[0], &pair[1], &mut lips_t);
    }
    for pair in inner_rings.windows(2) {
        strip(&pair[0], &pair[1], &mut inner_t);
    }
    if let Some(last) = inner_rings.last() {
        for k in 0..N {
            inner_t.push([last[k], last[(k + 1) % N], middle]);
        }
    }
    Layout {
        verts: b.verts,
        topology: Topology {
            skin: skin_t,
            lips: lips_t,
            inner: inner_t,
            feather,
        },
    }
}

/// The mesh of the mouth for the nine drawings' lips (in the order of `Shape::ALL`), the
/// boundary of the morph and the crop `[x, y, width, height]` the atlas holds of each drawing.
pub(crate) fn parts(lips: &[Lips], boundary: Ellipse, crop: [f64; 4]) -> Result<Vec<MeshPart>> {
    let rest = &lips[0].outer;
    let centre = mean(rest);
    let edge: Vec<Point> = rest
        .iter()
        .map(|p| ray_hit(centre, (p[1] - centre[1]).atan2(p[0] - centre[0]), boundary))
        .collect();
    let closed = |shape: Shape| matches!(shape, Shape::Rest | Shape::ClosedMbp);
    let drawn: Vec<Lips> = Shape::ALL
        .iter()
        .zip(lips)
        .map(|(shape, l)| Lips {
            outer: l.outer.clone(),
            inner: if closed(*shape) {
                collapse(&l.inner)
            } else {
                l.inner.clone()
            },
        })
        .collect();
    let widened: Vec<Lips> = Shape::ALL
        .iter()
        .zip(&drawn)
        .map(|(shape, l)| match WIDEN.iter().find(|(s, _)| s == shape) {
            None => l.clone(),
            Some((_, [sx, sy])) => {
                let c = mean(&l.inner);
                let grow = |p: &Point| [c[0] + (p[0] - c[0]) * sx, c[1] + (p[1] - c[1]) * sy];
                Lips {
                    outer: l.outer.iter().map(grow).collect(),
                    inner: l.inner.iter().map(grow).collect(),
                }
            }
        })
        .collect();
    // The skin runs from the lips out to the boundary: lips that reach it or pass it would fold the
    // rings of the skin back on themselves.
    let beyond = |p: &Point| {
        ((p[0] - boundary.cx) / boundary.rx).powi(2) + ((p[1] - boundary.cy) / boundary.ry).powi(2)
            >= 1.0
    };
    for (shape, (drawing, shown)) in Shape::ALL.iter().zip(drawn.iter().zip(&widened)) {
        if drawing.outer.iter().chain(&shown.outer).any(beyond) {
            return Err(Error::LipsOutside(shape.id().to_owned()));
        }
    }
    let in_picture = layout(&drawn, &edge, centre);
    let on_screen = layout(&widened, &edge, centre);
    let topology = &on_screen.topology;
    let cell = |shape: usize, p: Point| -> [f64; 2] {
        let (col, row) = ((shape % 3) as f64, (shape / 3) as f64);
        let u = (col * crop[2] + p[0] - crop[0]) / (3.0 * crop[2]);
        let v = (row * crop[3] + p[1] - crop[1]) / (3.0 * crop[3]);
        // A vertex never leaves its drawing's cell: the loader refuses a coordinate that does.
        [
            u.clamp(col / 3.0, (col + 1.0) / 3.0),
            v.clamp(row / 3.0, (row + 1.0) / 3.0),
        ]
    };
    let build = |id: PartKind, triangles: &[[usize; 3]]| -> MeshPart {
        let mut used: Vec<usize> = triangles.iter().flatten().copied().collect();
        used.sort_unstable();
        used.dedup();
        let index = |v: usize| used.binary_search(&v).unwrap_or(0) as u32;
        let shapes = Shape::ALL
            .iter()
            .enumerate()
            .map(|(i, shape)| {
                let flat = |points: &[Point], f: &dyn Fn(Point) -> [f64; 2]| -> Vec<f64> {
                    used.iter().flat_map(|v| f(points[*v])).collect()
                };
                let positions = flat(&on_screen.verts[i], &|p| {
                    [round(p[0], 100.0), round(p[1], 100.0)]
                });
                let textured = !(id == PartKind::Inner && closed(*shape));
                ShapeMesh {
                    id: shape.id().to_owned(),
                    positions,
                    uvs: textured.then(|| {
                        flat(&in_picture.verts[i], &|p| {
                            let uv = cell(i, p);
                            [round(uv[0], 1e5), round(uv[1], 1e5)]
                        })
                    }),
                }
            })
            .collect();
        MeshPart {
            id,
            triangles: triangles.iter().flatten().map(|v| index(*v)).collect(),
            alphas: (id == PartKind::Skin).then(|| {
                used.iter()
                    .map(|v| {
                        if topology.feather.contains(v) {
                            0.0
                        } else {
                            1.0
                        }
                    })
                    .collect()
            }),
            // The creases of the nearest drawing win over a grey average of all nine.
            texture_power: if id == PartKind::Skin { 2.0 } else { 1.0 },
            // The inside of the mouth is only there while a drawing with an aperture takes part.
            hide_when_empty: id == PartKind::Inner,
            shapes,
        }
    };
    Ok(vec![
        build(PartKind::Skin, &topology.skin),
        build(PartKind::Lips, &topology.lips),
        build(PartKind::Inner, &topology.inner),
    ])
}

fn round(value: f64, factor: f64) -> f64 {
    (value * factor).round() / factor
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lips of a drawing as an ellipse of half width `a` and half heights `outer` and `inner`.
    fn lips(a: f64, outer: f64, inner: f64) -> Lips {
        let contour = |half: f64, height: f64| -> Vec<Point> {
            (0..N)
                .map(|k| {
                    let t = std::f64::consts::PI * (k % (N / 2)) as f64 / (N / 2) as f64;
                    let sign = if k <= N / 2 { 1.0 } else { -1.0 };
                    [
                        100.0 - half * t.cos() * if k <= N / 2 { 1.0 } else { -1.0 },
                        50.0 + sign * height * t.sin(),
                    ]
                })
                .collect()
        };
        Lips {
            outer: contour(a + 8.0, outer),
            inner: contour(a, inner),
        }
    }

    #[test]
    fn a_closed_mouth_has_its_inner_contour_on_the_line_of_the_mouth() {
        let open = lips(40.0, 20.0, 12.0);
        let line = collapse(&open.inner);
        let heights: Vec<f64> = line.iter().map(|p| p[1]).collect();
        // Every point of the collapsed contour is on the mean of the two lips: the column
        // of the corner and of the middle have one height whichever lip they were on.
        assert!(
            (heights[N / 4] - heights[N - N / 4 - 1]).abs() < 6.0,
            "{heights:?}"
        );
        assert!(
            heights.iter().all(|y| (y - 50.0).abs() < 4.0),
            "{heights:?}"
        );
    }

    #[test]
    fn the_nine_drawings_share_one_triangulation_and_the_picture_follows_the_geometry() {
        let boundary = Ellipse {
            cx: 100.0,
            cy: 50.0,
            rx: 80.0,
            ry: 40.0,
            feather: 0.0,
        };
        let all: Vec<Lips> = (0..9)
            .map(|i| lips(30.0 + 3.0 * i as f64, 14.0, 4.0 + i as f64))
            .collect();
        let mesh = parts(&all, boundary, [10.0, 0.0, 180.0, 100.0]).unwrap();
        assert_eq!(mesh.len(), 3);
        for part in &mesh {
            let vertices = part.shapes[0].positions.len();
            assert!(part.shapes.iter().all(|s| s.positions.len() == vertices));
            assert!(part.triangles.iter().all(|t| (*t as usize) < vertices / 2));
        }
        // The skin's far ring lies on the boundary of the morph, and the clear ring is outside it.
        let skin = &mesh[0].shapes[0].positions;
        let edge = &skin[2 * 60..2 * 61];
        let normalised = ((edge[0] - 100.0) / 80.0).powi(2) + ((edge[1] - 50.0) / 40.0).powi(2);
        assert!((normalised - 1.0).abs() < 1e-6, "{normalised}");
    }

    #[test]
    fn lips_that_reach_the_edge_of_the_morph_are_refused_naming_the_frame() {
        let boundary = Ellipse {
            cx: 100.0,
            cy: 50.0,
            rx: 80.0,
            ry: 40.0,
            feather: 0.0,
        };
        let mut all: Vec<Lips> = (0..9).map(|_| lips(30.0, 14.0, 4.0)).collect();
        assert!(parts(&all, boundary, [10.0, 0.0, 180.0, 100.0]).is_ok());
        // The A drawing (the third) with an outer lip far below the boundary.
        all[2].outer[5][1] = 50.0 + 60.0;
        match parts(&all, boundary, [10.0, 0.0, 180.0, 100.0]) {
            Err(Error::LipsOutside(id)) => assert_eq!(id, "A"),
            other => panic!("{:?}", other.err().map(|e| e.kind())),
        }
    }
}
