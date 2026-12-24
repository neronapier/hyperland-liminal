use crate::{Point, Rect};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Segment {
    Move(Point),
    Line(Point),
    Quad(Point, Point),
    Cubic(Point, Point, Point),
    Close,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Path {
    pub segments: Vec<Segment>,
}

impl Path {
    /// The smallest rectangle with all its points, control ones included.
    pub fn bounds(&self) -> Rect {
        let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        let mut add = |p: Point| {
            b = [b[0].min(p.x), b[1].min(p.y), b[2].max(p.x), b[3].max(p.y)];
        };
        for s in &self.segments {
            match *s {
                Segment::Move(p) | Segment::Line(p) => add(p),
                Segment::Quad(a, p) => [a, p].into_iter().for_each(&mut add),
                Segment::Cubic(a, b, p) => [a, b, p].into_iter().for_each(&mut add),
                Segment::Close => {}
            }
        }
        if b[0] > b[2] {
            return Rect::default();
        }
        Rect {
            x: b[0],
            y: b[1],
            width: b[2] - b[0],
            height: b[3] - b[1],
        }
    }
}
