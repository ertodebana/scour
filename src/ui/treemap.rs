//! Squarified treemap layout.
//!
//! The algorithm arranges rectangles so that their aspect ratios stay close to
//! one, which makes small items still legible inside a terminal cell grid.
//! Rectangles are returned in normalised coordinates and are converted to cells
//! by the renderer.

/// A rectangle inside the treemap box.
///
/// The coordinates are expressed in cell units of the box that was laid out,
/// so they can be used directly as terminal cell offsets.
#[derive(Debug, Clone, Copy)]
pub struct Rect {
    /// Index into the item list that was laid out.
    pub index: usize,
    /// Left edge, in cells.
    pub x: f64,
    /// Top edge, in cells.
    pub y: f64,
    /// Width, in cells.
    pub w: f64,
    /// Height, in cells.
    pub h: f64,
}

impl Rect {
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

/// Lay out `(index, weight)` pairs inside the given box.
///
/// Weights are relative; they do not need to sum to anything in particular.
/// The returned rectangles cover the whole box.
pub fn squarify(items: &[(usize, f64)], width: f64, height: f64) -> Vec<Rect> {
    let mut out = Vec::new();
    if items.is_empty() || width <= 0.0 || height <= 0.0 {
        return out;
    }

    let total: f64 = items.iter().map(|(_, w)| *w).filter(|w| *w > 0.0).sum();
    if total <= 0.0 {
        return out;
    }

    // Scale the weights so that they exactly fill the available area.
    let scale = (width * height) / total;
    let mut scaled: Vec<(usize, f64)> = items
        .iter()
        .filter(|(_, w)| *w > 0.0)
        .map(|(index, w)| (*index, w * scale))
        .collect();
    scaled.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let mut x = 0.0f64;
    let mut y = 0.0f64;
    let mut w = width;
    let mut h = height;
    let mut cursor = 0usize;

    while cursor < scaled.len() {
        let side = w.min(h);
        if side <= 0.0 {
            break;
        }

        // Grow the row while the worst aspect ratio keeps improving.
        let mut row: Vec<(usize, f64)> = Vec::new();
        let mut row_sum = 0.0f64;
        let mut best = f64::INFINITY;
        let mut scan = cursor;
        while scan < scaled.len() {
            let candidate = scaled[scan].1;
            let proposed = row_sum + candidate;
            let ratio = worst_ratio(&row, candidate, side);
            if !row.is_empty() && ratio > best {
                break;
            }
            row.push(scaled[scan]);
            row_sum = proposed;
            best = ratio;
            scan += 1;
        }

        if row.is_empty() {
            break;
        }

        // Place the row along the shorter side of the remaining box.
        if w >= h {
            let row_width = row_sum / h;
            let mut offset = y;
            for (index, area) in &row {
                let row_height = area / row_width;
                out.push(Rect {
                    index: *index,
                    x,
                    y: offset,
                    w: row_width,
                    h: row_height,
                });
                offset += row_height;
            }
            x += row_width;
            w -= row_width;
        } else {
            let row_height = row_sum / w;
            let mut offset = x;
            for (index, area) in &row {
                let row_width = area / row_height;
                out.push(Rect {
                    index: *index,
                    x: offset,
                    y,
                    w: row_width,
                    h: row_height,
                });
                offset += row_width;
            }
            y += row_height;
            h -= row_height;
        }

        cursor = scan;
    }

    out
}

/// Worst aspect ratio of a candidate row laid out along a side of `side` units.
fn worst_ratio(row: &[(usize, f64)], extra: f64, side: f64) -> f64 {
    let mut sum = extra;
    let mut max = extra;
    let mut min = extra;
    for (_, area) in row {
        sum += area;
        max = max.max(*area);
        min = min.min(*area);
    }
    if sum <= 0.0 || min <= 0.0 {
        return f64::MAX;
    }
    let s2 = sum * sum;
    let w2 = side * side;
    (w2 * max / s2).max(s2 / (w2 * min))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_cover_the_whole_box() {
        let items = vec![(0, 5.0), (1, 3.0), (2, 1.0), (3, 1.0)];
        let rects = squarify(&items, 80.0, 24.0);
        assert_eq!(rects.len(), 4);
        let covered: f64 = rects.iter().map(|r| r.w * r.h).sum();
        assert!((covered - 80.0 * 24.0).abs() < 0.001);
    }

    #[test]
    fn rectangles_stay_inside_the_box() {
        let items = vec![(0, 9.0), (1, 4.0), (2, 2.0)];
        for rect in squarify(&items, 60.0, 20.0) {
            assert!(rect.x >= -0.001);
            assert!(rect.y >= -0.001);
            assert!(rect.x + rect.w <= 60.001);
            assert!(rect.y + rect.h <= 20.001);
        }
    }

    #[test]
    fn empty_input_produces_nothing() {
        assert!(squarify(&[], 10.0, 10.0).is_empty());
        assert!(squarify(&[(0, 0.0)], 10.0, 10.0).is_empty());
    }
}
