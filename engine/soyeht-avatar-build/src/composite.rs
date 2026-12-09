//! A frame an image model made, put over the source picture so that only what the frame is
//! about changes. A model that edits a picture redraws all of it a little: the whole head shifts
//! by a pixel or two, the skin tone drifts, the hair is not the same hair. The animation draws
//! small pieces of the frames over one picture and any such difference would show as a seam or
//! as a flicker, so a frame is made the source plus its own change, the way the lab made its first
//! avatar's (`sabio_frames.py`, Apache-2.0, the same authors):
//!
//! 1. line the frame up with the source on a band the edit does not touch (translation only);
//! 2. match its tone to the source on a ring around the region it may change;
//! 3. take it only where it really differs from the source inside that region, grown and
//!    feathered (a mouth), or inside the two eye ellipses (an eye frame);
//! 4. put the source everywhere else.

use crate::geometry::{Ellipse, Geometry};
use crate::picture::{Picture, Plane};

/// Which part of the face a frame is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Mouth,
    Eyes,
}

/// Where a pixel differs by more than this (of 255, in any colour) a mouth frame really changed.
const CHANGED: f32 = 28.0;
/// The change is grown by this many pixels, then closed by `CLOSE` so that a tooth between two
/// lips is not left out, and feathered.
const GROW: f64 = 9.0;
const CLOSE: f64 = 12.0;
const MASK_FEATHER: f64 = 8.0;
/// What the colour ring around a region is: from `RING_FROM` to `RING_TO` pixels outside it.
const RING_FROM: f64 = 12.0;
const RING_TO: f64 = 40.0;

/// The frame as the animation draws it, and how far it was moved to line it up.
pub(crate) struct Composited {
    pub picture: Picture,
    pub shift: [f64; 2],
    /// How many pixels of the picture differ from the source.
    pub changed: u32,
}

pub(crate) fn composite(
    base: &Picture,
    frame: &Picture,
    geometry: &Geometry,
    part: Part,
) -> Composited {
    let (regions, anchor): (Vec<Ellipse>, [f64; 4]) = match part {
        Part::Mouth => (vec![geometry.mouth_ellipse()], geometry.mouth_anchor()),
        Part::Eyes => (geometry.eye_ellipses().to_vec(), geometry.eye_anchor()),
    };
    let shift = align(base, frame, anchor);
    let mut moved = to_float(frame, shift);
    match_tone(&mut moved, base, &regions, geometry.scale);
    let mask = match part {
        Part::Mouth => mouth_mask(base, &moved, geometry),
        Part::Eyes => regions
            .iter()
            .map(|e| soft_ellipse(base.width as usize, base.height as usize, *e))
            .reduce(|a, b| Plane {
                v: a.v.iter().zip(&b.v).map(|(x, y)| x.max(*y)).collect(),
                ..a
            })
            .unwrap_or_else(|| Plane::zeros(base.width as usize, base.height as usize)),
    };
    let mut out = Picture::new(base.width, base.height);
    for (i, (pixel, source)) in out
        .rgb
        .as_chunks_mut::<3>()
        .0
        .iter_mut()
        .zip(base.rgb.as_chunks::<3>().0)
        .enumerate()
    {
        let m = mask.v[i];
        for c in 0..3 {
            let value = f32::from(source[c]) * (1.0 - m) + moved[i * 3 + c] * m;
            pixel[c] = (value + 0.5).clamp(0.0, 255.0) as u8;
        }
    }
    let changed = out
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(base.rgb.as_chunks::<3>().0)
        .filter(|(a, b)| a != b)
        .count() as u32;
    Composited {
        picture: out,
        shift,
        changed,
    }
}

/// The frame sampled where the source is, `frame(x + shift)`, as floats.
fn to_float(frame: &Picture, shift: [f64; 2]) -> Vec<f32> {
    let mut out = Vec::with_capacity(frame.rgb.len());
    for y in 0..frame.height {
        for x in 0..frame.width {
            let p = if shift == [0.0, 0.0] {
                frame.pixel(x, y).map(f64::from)
            } else {
                frame.sample(f64::from(x) + shift[0], f64::from(y) + shift[1])
            };
            out.extend(p.map(|v| v as f32));
        }
    }
    out
}

/// The translation that lines `frame` up with `base` on the `anchor` band, by the enhanced
/// correlation coefficient maximisation (Evangelidis and Psarakis, 2008): the criterion is blind
/// to a gain and an offset of the brightness, so a frame whose tone drifted lines up all the same.
/// Zero when the band has no texture to hold on to or the search does not settle.
pub(crate) fn align(base: &Picture, frame: &Picture, anchor: [f64; 4]) -> [f64; 2] {
    // The smoothing of the images before they are compared: a 5-by-5 Gaussian.
    const SMOOTH: f64 = 1.1;
    const ITERATIONS: usize = 100;
    const SETTLED: f64 = 1e-4;
    let template = base.gray().blur(SMOOTH);
    let input = frame.gray().blur(SMOOTH);
    let (w, h) = (template.width, template.height);
    let clip = |v: f64, max: usize| v.round().clamp(0.0, max as f64) as usize;
    let (x0, y0, x1, y1) = (
        clip(anchor[0], w - 1),
        clip(anchor[1], h - 1),
        clip(anchor[2], w - 1),
        clip(anchor[3], h - 1),
    );
    if x1 <= x0 + 8 || y1 <= y0 + 8 {
        return [0.0, 0.0];
    }
    let gradient = |x: f64, y: f64| {
        (
            (input.sample(x + 1.0, y) - input.sample(x - 1.0, y)) / 2.0,
            (input.sample(x, y + 1.0) - input.sample(x, y - 1.0)) / 2.0,
        )
    };
    let mut shift = [0.0f64; 2];
    for _ in 0..ITERATIONS {
        // The pixels of the band whose position in the frame is inside it.
        let mut samples: Vec<(f64, f64, f64, f64)> = Vec::new();
        for y in y0..y1 {
            for x in x0..x1 {
                let (px, py) = (x as f64 + shift[0], y as f64 + shift[1]);
                if px < 1.0 || py < 1.0 || px > (w - 2) as f64 || py > (h - 2) as f64 {
                    continue;
                }
                let (gx, gy) = gradient(px, py);
                samples.push((
                    f64::from(input.sample(px, py)),
                    f64::from(template.at(x, y)),
                    f64::from(gx),
                    f64::from(gy),
                ));
            }
        }
        let n = samples.len() as f64;
        if n < 64.0 {
            return [0.0, 0.0];
        }
        let mean_input = samples.iter().map(|s| s.0).sum::<f64>() / n;
        let mean_template = samples.iter().map(|s| s.1).sum::<f64>() / n;
        let (mut ii, mut it) = (0.0, 0.0);
        let (mut hxx, mut hxy, mut hyy) = (0.0, 0.0, 0.0);
        let (mut jix, mut jiy, mut jtx, mut jty) = (0.0, 0.0, 0.0, 0.0);
        for (i, t, gx, gy) in &samples {
            let (iz, tz) = (i - mean_input, t - mean_template);
            ii += iz * iz;
            it += iz * tz;
            hxx += gx * gx;
            hxy += gx * gy;
            hyy += gy * gy;
            jix += gx * iz;
            jiy += gy * iz;
            jtx += gx * tz;
            jty += gy * tz;
        }
        let det = hxx * hyy - hxy * hxy;
        if det.abs() < 1e-9 {
            return [0.0, 0.0];
        }
        let inverse = |a: f64, b: f64| ((hyy * a - hxy * b) / det, (hxx * b - hxy * a) / det);
        let (hix, hiy) = inverse(jix, jiy);
        let numerator = ii - (jix * hix + jiy * hiy);
        let denominator = it - (jtx * hix + jty * hiy);
        if denominator.abs() < 1e-9 {
            return [0.0, 0.0];
        }
        let lambda = numerator / denominator;
        let (dx, dy) = inverse(lambda * jtx - jix, lambda * jty - jiy);
        if !dx.is_finite() || !dy.is_finite() || dx.abs() > 16.0 || dy.abs() > 16.0 {
            return [0.0, 0.0];
        }
        shift[0] += dx;
        shift[1] += dy;
        if dx.hypot(dy) < SETTLED {
            break;
        }
    }
    if shift[0].abs() > 24.0 || shift[1].abs() > 24.0 {
        return [0.0, 0.0];
    }
    shift
}

fn inside(e: &Ellipse, x: f64, y: f64, grow: f64) -> bool {
    ((x - e.cx) / (e.rx + grow)).powi(2) + ((y - e.cy) / (e.ry + grow)).powi(2) <= 1.0
}

/// Moves the frame's tone on the ring around the regions to the source's, one number a colour.
fn match_tone(frame: &mut [f32], base: &Picture, regions: &[Ellipse], scale: f64) {
    let (from, to) = (RING_FROM * scale, RING_TO * scale);
    let (mut sum_frame, mut sum_base, mut count) = ([0.0f64; 3], [0.0f64; 3], 0.0f64);
    for y in 0..base.height {
        for x in 0..base.width {
            let (fx, fy) = (f64::from(x), f64::from(y));
            let on_ring = regions
                .iter()
                .any(|e| inside(e, fx, fy, to) && !inside(e, fx, fy, from));
            if !on_ring {
                continue;
            }
            let at = (y as usize * base.width as usize + x as usize) * 3;
            let source = base.pixel(x, y);
            for c in 0..3 {
                sum_frame[c] += f64::from(frame[at + c]);
                sum_base[c] += f64::from(source[c]);
            }
            count += 1.0;
        }
    }
    if count == 0.0 {
        return;
    }
    let offset = [0, 1, 2].map(|c| ((sum_base[c] - sum_frame[c]) / count) as f32);
    for pixel in frame.as_chunks_mut::<3>().0 {
        for c in 0..3 {
            pixel[c] = (pixel[c] + offset[c]).clamp(0.0, 255.0);
        }
    }
}

/// An ellipse that is 1 inside and falls to 0 over its feather: the filled ellipse, blurred by
/// the Gaussian that a window of `2 * feather + 1` pixels has.
fn soft_ellipse(width: usize, height: usize, e: Ellipse) -> Plane {
    let mut out = Plane::zeros(width, height);
    let sigma = e.feather / 2.0;
    let pad = (sigma * 4.0).ceil() + 2.0;
    let x0 = ((e.cx - e.rx - pad).floor().max(0.0)) as usize;
    let y0 = ((e.cy - e.ry - pad).floor().max(0.0)) as usize;
    let x1 = (((e.cx + e.rx + pad).ceil()) as usize + 1).min(width);
    let y1 = (((e.cy + e.ry + pad).ceil()) as usize + 1).min(height);
    if x1 <= x0 || y1 <= y0 {
        return out;
    }
    let mut window = Plane::zeros(x1 - x0, y1 - y0);
    for y in y0..y1 {
        for x in x0..x1 {
            if inside(&e, x as f64, y as f64, 0.0) {
                window.v[(y - y0) * window.width + (x - x0)] = 1.0;
            }
        }
    }
    let soft = window.blur(sigma);
    for y in y0..y1 {
        for x in x0..x1 {
            out.v[y * width + x] = soft.v[(y - y0) * soft.width + (x - x0)].clamp(0.0, 1.0);
        }
    }
    out
}

/// The offsets inside a disc of `radius` pixels.
fn disc(radius: f64) -> Vec<(isize, isize)> {
    let r = radius.ceil() as isize;
    (-r..=r)
        .flat_map(|dy| (-r..=r).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| ((dx * dx + dy * dy) as f64) <= radius * radius + 0.5)
        .collect()
}

fn dilate(mask: &[bool], width: usize, height: usize, kernel: &[(isize, isize)]) -> Vec<bool> {
    let mut out = vec![false; mask.len()];
    for y in 0..height {
        for x in 0..width {
            if !mask[y * width + x] {
                continue;
            }
            for (dx, dy) in kernel {
                let (xx, yy) = (x as isize + dx, y as isize + dy);
                if xx >= 0 && yy >= 0 && (xx as usize) < width && (yy as usize) < height {
                    out[yy as usize * width + xx as usize] = true;
                }
            }
        }
    }
    out
}

/// Where a mouth frame really differs from the source, as a soft mask: the pixels that differ
/// inside the limit ellipse and touch the mouth, grown, closed and feathered, with a small
/// ellipse around the lips always in.
fn mouth_mask(base: &Picture, frame: &[f32], geometry: &Geometry) -> Plane {
    let (width, height) = (base.width as usize, base.height as usize);
    let limit = geometry.mouth_limit();
    let scale = geometry.scale;
    let margin = (GROW + CLOSE + MASK_FEATHER * 4.0) * scale + 8.0;
    let x0 = ((limit.cx - limit.rx - margin).floor().max(0.0)) as usize;
    let y0 = ((limit.cy - limit.ry - margin).floor().max(0.0)) as usize;
    let x1 = (((limit.cx + limit.rx + margin).ceil()) as usize + 1).min(width);
    let y1 = (((limit.cy + limit.ry + margin).ceil()) as usize + 1).min(height);
    let mut out = Plane::zeros(width, height);
    if x1 <= x0 || y1 <= y0 {
        return out;
    }
    let (w, h) = (x1 - x0, y1 - y0);
    // The difference of the two pictures once each is smoothed, the largest over the colours.
    let mut difference = vec![0.0f32; w * h];
    for c in 0..3 {
        let mut a = Plane::zeros(w, h);
        let mut b = Plane::zeros(w, h);
        for y in 0..h {
            for x in 0..w {
                let at = ((y0 + y) * width + x0 + x) * 3 + c;
                a.v[y * w + x] = frame[at];
                b.v[y * w + x] = f32::from(base.rgb[at]);
            }
        }
        let (a, b) = (a.blur(1.5), b.blur(1.5));
        for (d, (x, y)) in difference.iter_mut().zip(a.v.iter().zip(&b.v)) {
            *d = d.max((x - y).abs());
        }
    }
    let in_limit = |x: usize, y: usize| inside(&limit, (x0 + x) as f64, (y0 + y) as f64, 0.0);
    let changed: Vec<bool> = (0..w * h)
        .map(|i| difference[i] > CHANGED && in_limit(i % w, i / w))
        .collect();
    // Only what is connected to the mouth: a component that reaches the window around its centre.
    let (cx, cy) = (
        geometry.mouth_centre[0] - x0 as f64,
        geometry.mouth_centre[1] - y0 as f64,
    );
    let (reach_x, reach_y) = (40.0 * scale, 25.0 * scale);
    let touches =
        |x: usize, y: usize| (x as f64 - cx).abs() <= reach_x && (y as f64 - cy).abs() <= reach_y;
    let mut keep = vec![false; w * h];
    let mut seen = vec![false; w * h];
    for start in 0..w * h {
        if !changed[start] || seen[start] {
            continue;
        }
        let mut component = vec![start];
        let mut next = 0;
        seen[start] = true;
        let mut reaches = false;
        while next < component.len() {
            let at = component[next];
            next += 1;
            let (x, y) = (at % w, at / w);
            reaches |= touches(x, y);
            for dy in -1isize..=1 {
                for dx in -1isize..=1 {
                    let (xx, yy) = (x as isize + dx, y as isize + dy);
                    if xx < 0 || yy < 0 || xx as usize >= w || yy as usize >= h {
                        continue;
                    }
                    let to = yy as usize * w + xx as usize;
                    if changed[to] && !seen[to] {
                        seen[to] = true;
                        component.push(to);
                    }
                }
            }
        }
        if reaches {
            for at in component {
                keep[at] = true;
            }
        }
    }
    let grown = dilate(&keep, w, h, &disc(GROW * scale));
    let close = disc(CLOSE * scale);
    let closed = {
        let dilated = dilate(&grown, w, h, &close);
        let outside: Vec<bool> = dilated.iter().map(|v| !v).collect();
        let eroded_outside = dilate(&outside, w, h, &close);
        // Erosion of the dilated mask is the complement of the dilation of its complement.
        eroded_outside.iter().map(|v| !v).collect::<Vec<bool>>()
    };
    let small = Ellipse {
        cx,
        cy,
        rx: (0.55 * geometry.mouth_width).floor(),
        ry: (0.18 * geometry.mouth_width).floor(),
        feather: 1.0,
    };
    let mut mask = Plane::zeros(w, h);
    for y in 0..h {
        for x in 0..w {
            let on = closed[y * w + x] || inside(&small, x as f64, y as f64, 0.0);
            if on && in_limit(x, y) {
                mask.v[y * w + x] = 1.0;
            }
        }
    }
    let soft = mask.blur(MASK_FEATHER * scale / 2.0);
    for y in 0..h {
        for x in 0..w {
            out.v[(y0 + y) * width + x0 + x] = soft.v[y * w + x].clamp(0.0, 1.0);
        }
    }
    out
}
