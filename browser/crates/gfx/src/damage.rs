use crate::{DisplayList, Filter, Item, PixelRect, Rect, Transform};

/// Above this many separate places, a single one with all of them costs less.
const MOST: usize = 6;

impl DisplayList {
    /// Where the pixels can be different between this list and `new`.
    pub fn damage(&self, new: &Self, scale: f32) -> Vec<PixelRect> {
        let (a, b) = (&self.items, &new.items);
        let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
        let end = a[start..]
            .iter()
            .rev()
            .zip(b[start..].iter().rev())
            .take_while(|(x, y)| x == y)
            .count();
        let (ea, eb) = (a.len() - end, b.len() - end);
        if start == ea && start == eb {
            return vec![];
        }
        let mut out: Vec<PixelRect> = vec![];
        for (list, last) in [(a, ea), (b, eb)] {
            for r in bounds(&list[..last], start, scale) {
                match r {
                    Some(r) => add(&mut out, r),
                    // Something opens or closes here: what comes after changes too.
                    None => return vec![everything()],
                }
            }
        }
        out
    }
}

fn everything() -> PixelRect {
    PixelRect::new(0, 0, i32::MAX, i32::MAX)
}

fn add(all: &mut Vec<PixelRect>, mut r: PixelRect) {
    if r.is_empty() {
        return;
    }
    // Those it touches become one.
    while let Some(i) = all
        .iter()
        .position(|o| !o.grown(8).intersect(&r).is_empty())
    {
        r = r.union(&all.swap_remove(i));
    }
    all.push(r);
    if all.len() > MOST {
        let one = all.iter().fold(PixelRect::default(), |a, b| a.union(b));
        *all = vec![one];
    }
}

/// What each item takes from `start` on. `None` if some group is not whole.
fn bounds(items: &[Item], start: usize, scale: f32) -> Vec<Option<PixelRect>> {
    let mut now = Transform::scale(scale, scale);
    let mut clip = Rect::new(-1e7, -1e7, 2e7, 2e7);
    let mut reach = 0.0;
    let mut stack = vec![];
    let mut out = vec![];
    let mut least = usize::MAX;
    for (i, item) in items.iter().enumerate() {
        if i == start {
            least = stack.len();
        }
        let r = match item {
            Item::Pop => {
                if let Some(s) = stack.pop() {
                    (now, clip, reach) = s;
                }
                if i >= start && stack.len() < least {
                    return vec![None];
                }
                continue;
            }
            Item::PushClip { rect, .. } => {
                stack.push((now, clip, reach));
                clip = clip.intersect(&now.apply_rect(*rect));
                continue;
            }
            Item::PushClipPath { path, .. } => {
                stack.push((now, clip, reach));
                clip = clip.intersect(&now.apply_rect(path.bounds()));
                continue;
            }
            Item::PushLayer {
                transform, filters, ..
            } => {
                stack.push((now, clip, reach));
                now = now.over(transform);
                for f in filters {
                    reach += scale
                        * match f {
                            Filter::Blur(s) => s * 3.0,
                            Filter::DropShadow { offset, blur, .. } => {
                                blur * 3.0 + offset.x.abs().max(offset.y.abs())
                            }
                            Filter::Matrix(_) => 0.0,
                        };
                }
                clip = clip.grown([reach; 4]);
                continue;
            }
            _ if i < start => continue,
            Item::Fill { rect, .. } | Item::Border { rect, .. } | Item::Image { rect, .. } => *rect,
            Item::Shadow { rect, inset, .. } if *inset => *rect,
            Item::Shadow {
                rect,
                blur,
                spread,
                offset,
                ..
            } => rect
                .moved(offset.x, offset.y)
                .grown([blur * 1.5 + spread.max(0.0); 4]),
            Item::Path { path, .. } => path.bounds(),
            Item::Glyphs { size, glyphs, .. } => {
                let mut b: Option<Rect> = None;
                for g in glyphs {
                    let r = Rect::new(g.at.x - size, g.at.y - size * 1.5, size * 3.0, size * 2.5);
                    b = Some(b.map_or(r, |b| b.union(&r)));
                }
                b.unwrap_or_default()
            }
        };
        let r = now.apply_rect(r).grown([reach + 1.0; 4]).intersect(&clip);
        out.push(Some(PixelRect::around(r)));
    }
    if stack.len() != least && least != usize::MAX {
        return vec![None];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Color, Corners, Paint};

    fn fill(x: f32, c: Color) -> Item {
        Item::Fill {
            rect: Rect::new(x, 0.0, 10.0, 10.0),
            corners: Corners::default(),
            paint: Paint::Solid(c),
        }
    }

    #[test]
    fn only_what_changes() {
        let list = |c| DisplayList {
            items: vec![
                fill(0.0, Color::BLACK),
                fill(100.0, c),
                fill(200.0, Color::BLACK),
            ],
        };
        let (a, b) = (list(Color::BLACK), list(Color::WHITE));
        assert_eq!(a.damage(&a, 2.0), []);
        assert_eq!(
            a.damage(&b, 2.0),
            [PixelRect::new(199, 0, 22, 21)].map(|r| PixelRect {
                y: -1,
                height: 22,
                ..r
            })
        );
        let shorter = DisplayList {
            items: a.items[..2].to_vec(),
        };
        assert_eq!(a.damage(&shorter, 1.0), [PixelRect::new(199, -1, 12, 12)]);
    }

    #[test]
    fn a_change_of_group_is_everything() {
        let clip = Item::PushClip {
            rect: Rect::new(0.0, 0.0, 50.0, 50.0),
            corners: Corners::default(),
        };
        let a = DisplayList {
            items: vec![fill(0.0, Color::BLACK)],
        };
        let mut b = a.clone();
        b.items.insert(0, clip);
        assert_eq!(a.damage(&b, 1.0), [everything()]);
    }
}
