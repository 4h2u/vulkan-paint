use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const ZERO: Self = Self { x: 0, y: 0 };

    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    /// Component-wise offset with saturating arithmetic.
    pub const fn offset(self, dx: i32, dy: i32) -> Self {
        Self::new(self.x.saturating_add(dx), self.y.saturating_add(dy))
    }

    pub fn to_f32(self) -> [f32; 2] {
        [self.x as f32, self.y as f32]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Self { width, height }
    }

    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.width as i32)
    }

    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.height as i32)
    }

    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn area(self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }

    pub fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    pub fn translate(self, dx: i32, dy: i32) -> Self {
        Self::new(
            self.x.saturating_add(dx),
            self.y.saturating_add(dy),
            self.width,
            self.height,
        )
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        if self.is_empty() || other.is_empty() {
            return None;
        }
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        if x1 <= x0 || y1 <= y0 {
            return None;
        }
        Some(Self::new(x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
    }

    /// Smallest rectangle covering both inputs, or `None` if both are empty.
    pub fn union(self, other: Self) -> Option<Self> {
        match (self.is_empty(), other.is_empty()) {
            (true, true) => None,
            (true, false) => Some(other),
            (false, true) => Some(self),
            (false, false) => {
                let x0 = self.x.min(other.x);
                let y0 = self.y.min(other.y);
                let x1 = self.right().max(other.right());
                let y1 = self.bottom().max(other.bottom());
                Some(Self::new(
                    x0,
                    y0,
                    u32::try_from(i64::from(x1) - i64::from(x0)).unwrap_or(u32::MAX),
                    u32::try_from(i64::from(y1) - i64::from(y0)).unwrap_or(u32::MAX),
                ))
            }
        }
    }

    /// Axis-aligned rectangle spanned by two corners. Accepts the corners in
    /// any order and saturates instead of overflowing for extreme coordinates.
    pub fn from_points(a: Point, b: Point) -> Self {
        let x0 = a.x.min(b.x);
        let y0 = a.y.min(b.y);
        let x1 = a.x.max(b.x);
        let y1 = a.y.max(b.y);
        let span = |lo: i32, hi: i32| (i64::from(hi) - i64::from(lo)).min(i32::MAX as i64) as u32;
        Self::new(x0, y0, span(x0, x1), span(y0, y1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_intersection_and_containment() {
        let a = Rect::new(0, 0, 10, 10);
        let b = Rect::new(5, 5, 10, 10);
        assert_eq!(a.intersect(b), Some(Rect::new(5, 5, 5, 5)));
        assert!(a.contains(Point::new(9, 9)));
        assert!(!a.contains(Point::new(10, 9)));
        assert_eq!(a.intersect(Rect::new(20, 20, 5, 5)), None);
        assert_eq!(a.intersect(Rect::new(0, 0, 0, 5)), None);
    }

    #[test]
    fn from_points_normalises_corners() {
        assert_eq!(
            Rect::from_points(Point::new(9, 7), Point::new(2, 3)),
            Rect::new(2, 3, 7, 4)
        );
        assert_eq!(
            Rect::from_points(Point::new(4, 4), Point::new(4, 4)),
            Rect::new(4, 4, 0, 0)
        );
    }

    #[test]
    fn from_points_does_not_overflow_on_extreme_coordinates() {
        let r = Rect::from_points(
            Point::new(i32::MIN, i32::MIN),
            Point::new(i32::MAX, i32::MAX),
        );
        assert_eq!(r.x, i32::MIN);
        assert!(r.width > 0 && r.height > 0);
        // Must not panic while computing edges.
        let _ = (r.right(), r.bottom());
    }

    #[test]
    fn union_and_translate() {
        let a = Rect::new(0, 0, 4, 4);
        let b = Rect::new(2, 2, 4, 4);
        assert_eq!(a.union(b), Some(Rect::new(0, 0, 6, 6)));
        assert_eq!(a.union(Rect::new(0, 0, 0, 0)), Some(a));
        assert_eq!(a.translate(3, 4), Rect::new(3, 4, 4, 4));
        assert!(Rect::new(0, 0, 0, 0).area() == 0);
        assert_eq!(Size::new(4, 5).area(), 20);
    }
}
