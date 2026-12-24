#![cfg_attr(not(feature = "wgpu"), allow(dead_code))]
//! Shared fill geometry preparation for backends that need triangles.
//!
//! A filled path is described by its outline. The CPU-style backends fill that
//! outline directly (SVG, PDF, tiny-skia), while a triangle rasteriser needs an
//! explicit mesh. This module turns a simple ring into a **non-overlapping**
//! triangulation so a backend never has to resolve overlap with a stencil pass.
//!
//! The strategy is picked from the geometry itself, never from the mark that
//! produced it:
//!
//! * a convex ring becomes a fan;
//! * an x- or y-monotone ring (areas, bands, ribbons, stepped polygons) becomes
//!   a linear strip in O(n);
//! * any other simple ring of moderate size is ear-clipped;
//! * multi-ring paths, self-intersecting input and very large non-monotone rings
//!   return `None`, so the caller can fall back to a generic coverage method.

use crate::Precision;

/// A triangle as indices into the caller's ring.
type Tri = [u32; 3];

/// Largest ring handed to the quadratic ear-clipper. Bigger non-monotone rings
/// are rare and are cheaper to leave to the backend's stencil fallback than to
/// spend a long serial loop on.
const MAX_EAR_CLIP: usize = 256;

/// Triangulates one simple closed ring without overlap.
///
/// Indices in the returned triangles refer to `points`. `None` means the input
/// is not a simple ring this module can triangulate safely; the caller should
/// use its generic fallback.
pub(crate) fn triangulate_ring(points: &[(Precision, Precision)]) -> Option<Vec<Tri>> {
    // Drop consecutive duplicates (including a repeated closing point) while
    // remembering the original indices so callers can keep their vertex buffer.
    let mut ids: Vec<u32> = Vec::with_capacity(points.len());
    for (index, point) in points.iter().enumerate() {
        if !point.0.is_finite() || !point.1.is_finite() {
            return None;
        }
        if let Some(&last) = ids.last()
            && points[last as usize] == *point
        {
            continue;
        }
        ids.push(index as u32);
    }
    while ids.len() > 1 && points[ids[0] as usize] == points[*ids.last()? as usize] {
        ids.pop();
    }
    if ids.len() < 3 {
        return None;
    }

    let ring: Vec<(f64, f64)> = ids
        .iter()
        .map(|&index| {
            let p = points[index as usize];
            (p.0 as f64, p.1 as f64)
        })
        .collect();
    let area = signed_area2(&ring);
    if area.abs() < 1e-9 {
        return None;
    }

    if is_convex(&ring, area) {
        return Some(fan(&ring, &ids));
    }
    if let Some(tris) = monotone_strip(&ring, &ids, 0) {
        return Some(tris);
    }
    if let Some(tris) = monotone_strip(&ring, &ids, 1) {
        return Some(tris);
    }
    if ring.len() <= MAX_EAR_CLIP {
        return ear_clip(&ring, &ids, area);
    }
    None
}

/// Twice the signed area of a ring.
fn signed_area2(ring: &[(f64, f64)]) -> f64 {
    let mut sum = 0.0;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        sum += a.0 * b.1 - b.0 * a.1;
    }
    sum
}

/// Cross product of `(b - a) x (c - b)`.
fn turn(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> f64 {
    (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0)
}

/// Cross product of `(b - a) x (p - a)`.
fn side(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

fn is_convex(ring: &[(f64, f64)], area: f64) -> bool {
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    let n = ring.len();
    for i in 0..n {
        let a = ring[i];
        let b = ring[(i + 1) % n];
        let c = ring[(i + 2) % n];
        if turn(a, b, c) * sign < -1e-9 {
            return false;
        }
    }
    true
}

fn fan(ring: &[(f64, f64)], ids: &[u32]) -> Vec<Tri> {
    let mut tris = Vec::with_capacity(ring.len().saturating_sub(2));
    for i in 1..ring.len() - 1 {
        let area = side(ring[0], ring[i], ring[i + 1]);
        if area.abs() > 1e-12 {
            tris.push([ids[0], ids[i], ids[i + 1]]);
        }
    }
    tris
}

/// Triangulates a ring that is monotone along `axis` (0 = x, 1 = y) by sweeping
/// the two monotone chains between the extremes.
fn monotone_strip(ring: &[(f64, f64)], ids: &[u32], axis: usize) -> Option<Vec<Tri>> {
    let n = ring.len();
    let axis_of = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };

    let mut imin = 0usize;
    let mut imax = 0usize;
    for i in 1..n {
        if axis_of(ring[i]) < axis_of(ring[imin]) {
            imin = i;
        }
        if axis_of(ring[i]) > axis_of(ring[imax]) {
            imax = i;
        }
    }
    if imin == imax {
        return None;
    }

    // Chain A walks forward from min to max; chain B walks backward.
    let mut chain_a = vec![imin];
    let mut i = imin;
    loop {
        i = (i + 1) % n;
        chain_a.push(i);
        if i == imax {
            break;
        }
        if chain_a.len() > n {
            return None;
        }
    }
    let mut chain_b = vec![imin];
    let mut j = imin;
    loop {
        j = (j + n - 1) % n;
        chain_b.push(j);
        if j == imax {
            break;
        }
        if chain_b.len() > n {
            return None;
        }
    }

    let eps = 1e-9;
    for chain in [&chain_a, &chain_b] {
        for w in chain.windows(2) {
            if axis_of(ring[w[1]]) + eps < axis_of(ring[w[0]]) {
                return None;
            }
        }
    }

    let mut tris = Vec::with_capacity(n.saturating_sub(2));
    let mut ia = 1usize;
    let mut ib = 1usize;
    while ia < chain_a.len() || ib < chain_b.len() {
        let advance_a = if ia >= chain_a.len() {
            false
        } else if ib >= chain_b.len() {
            true
        } else {
            axis_of(ring[chain_a[ia]]) <= axis_of(ring[chain_b[ib]])
        };
        if advance_a {
            let prev = chain_a[ia - 1];
            let cur = chain_a[ia];
            let other = chain_b[ib - 1];
            if prev != cur && prev != other && cur != other {
                tris.push([ids[prev], ids[cur], ids[other]]);
            }
            ia += 1;
        } else {
            let prev = chain_b[ib - 1];
            let cur = chain_b[ib];
            let other = chain_a[ia - 1];
            if prev != cur && prev != other && cur != other {
                tris.push([ids[other], ids[prev], ids[cur]]);
            }
            ib += 1;
        }
    }
    Some(tris)
}

/// Generic ear-clipping fallback for small simple rings.
fn ear_clip(ring: &[(f64, f64)], ids: &[u32], area: f64) -> Option<Vec<Tri>> {
    let sign = if area > 0.0 { 1.0 } else { -1.0 };
    let mut verts: Vec<usize> = (0..ring.len()).collect();
    let mut tris = Vec::with_capacity(ring.len().saturating_sub(2));
    let eps = 1e-9;

    while verts.len() > 3 {
        let m = verts.len();
        let mut clipped = false;
        for k in 0..m {
            let prev = verts[(k + m - 1) % m];
            let cur = verts[k];
            let next = verts[(k + 1) % m];
            if turn(ring[prev], ring[cur], ring[next]) * sign <= eps {
                continue;
            }
            let mut blocked = false;
            for &other in &verts {
                if other == prev || other == cur || other == next {
                    continue;
                }
                let p = ring[other];
                let c1 = side(ring[prev], ring[cur], p) * sign;
                let c2 = side(ring[cur], ring[next], p) * sign;
                let c3 = side(ring[next], ring[prev], p) * sign;
                if c1 >= -eps && c2 >= -eps && c3 >= -eps {
                    blocked = true;
                    break;
                }
            }
            if blocked {
                continue;
            }
            tris.push([ids[prev], ids[cur], ids[next]]);
            verts.remove(k);
            clipped = true;
            break;
        }
        if !clipped {
            return None;
        }
        if tris.len() > ring.len() {
            return None;
        }
    }

    if verts.len() == 3 {
        let (a, b, c) = (verts[0], verts[1], verts[2]);
        if turn(ring[a], ring[b], ring[c]).abs() > 1e-12 {
            tris.push([ids[a], ids[b], ids[c]]);
        }
    }
    Some(tris)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn triangle_area_sum(ring: &[(Precision, Precision)], tris: &[Tri]) -> f64 {
        // Abs per triangle: if triangles overlapped, the sum would exceed the
        // polygon's area; if any were missing, it would fall short.
        tris.iter()
            .map(|t| {
                let a = ring[t[0] as usize];
                let b = ring[t[1] as usize];
                let c = ring[t[2] as usize];
                let cross = (b.0 - a.0) as f64 * (c.1 - a.1) as f64
                    - (b.1 - a.1) as f64 * (c.0 - a.0) as f64;
                (cross * 0.5).abs()
            })
            .sum()
    }

    #[test]
    fn convex_ring_fans_without_overlap() {
        let ring = [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let tris = triangulate_ring(&ring).unwrap();
        assert_eq!(tris.len(), 2);
        assert!((triangle_area_sum(&ring, &tris) - 100.0).abs() < 1e-4);
    }

    #[test]
    fn monotone_area_strip_covers_the_polygon_once() {
        // Upper boundary wiggle + straight baseline, as mark_area produces.
        let mut ring = Vec::new();
        let n = 200;
        for i in 0..n {
            let x = i as f32 * 0.5;
            ring.push((x, (x * 0.1).sin() * 2.0 + 18.0));
        }
        for i in (0..n).rev() {
            let x = i as f32 * 0.5;
            ring.push((x, 12.0));
        }
        let tris = triangulate_ring(&ring).unwrap();
        assert!(tris.len() + 3 >= ring.len() && tris.len() <= ring.len() - 2);
        let expected = signed_area2(
            &ring
                .iter()
                .map(|&(x, y)| (x as f64, y as f64))
                .collect::<Vec<_>>(),
        ) * 0.5;
        assert!((triangle_area_sum(&ring, &tris) - expected.abs()).abs() < 1e-2);
    }

    #[test]
    fn star_ear_clips_without_overlap() {
        let mut ring = Vec::new();
        for i in 0..10 {
            let angle = -std::f64::consts::FRAC_PI_2 + std::f64::consts::PI * i as f64 / 5.0;
            let r = if i % 2 == 0 { 10.0 } else { 3.75 };
            ring.push(((r * angle.cos()) as f32, (r * angle.sin()) as f32));
        }
        let tris = triangulate_ring(&ring).unwrap();
        assert_eq!(tris.len(), 8);
        let ring_f64: Vec<(f64, f64)> = ring.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
        let expected = signed_area2(&ring_f64).abs() * 0.5;
        assert!((triangle_area_sum(&ring, &tris) - expected).abs() < 1e-2);
    }

    #[test]
    fn self_intersecting_ring_is_rejected() {
        let bowtie = [(0.0, 0.0), (10.0, 10.0), (10.0, 0.0), (0.0, 10.0)];
        assert!(triangulate_ring(&bowtie).is_none());
    }
}
