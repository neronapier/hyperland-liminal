//! The icons of the window, on a grid of 20 and all with the same line.
use lb_gfx::{Cap, Join, Path, Point, Rect, Stroke, Transform};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Close,
    Plus,
    Star,
    Lock,
    Warning,
    Download,
    Menu,
    Search,
    Globe,
    File,
    Info,
    Clock,
    Up,
    Down,
    Minus,
    Copy,
    Open,
    Folder,
}

impl Icon {
    /// Only `M`, `L`, `C`, `Z` and, for circles, `O x y radius`.
    fn data(self) -> &'static str {
        match self {
            Self::Back => "M15.5 10L4.5 10M9.5 5L4.5 10L9.5 15",
            Self::Forward => "M4.5 10L15.5 10M10.5 5L15.5 10L10.5 15",
            Self::Reload => {
                "M15.4 7.4C14.4 5.4 12.4 4 10 4C6.7 4 4 6.7 4 10C4 13.3 6.7 16 10 16C12.6 16 14.8 14.4 15.6 12\
                 M15.6 3.8L15.6 7.5L11.9 7.5"
            }
            Self::Close => "M5.8 5.8L14.2 14.2M14.2 5.8L5.8 14.2",
            Self::Plus => "M10 4.8L10 15.2M4.8 10L15.2 10",
            Self::Minus => "M4.8 10L15.2 10",
            Self::Star => {
                "M10 3.2L12.1 7.5L16.8 8.2L13.4 11.5L14.2 16.2L10 14L5.8 16.2L6.6 11.5L3.2 8.2L7.9 7.5Z"
            }
            Self::Lock => {
                "M5.5 9L14.5 9L14.5 16L5.5 16ZM7.2 9L7.2 6.6C7.2 3 12.8 3 12.8 6.6L12.8 9"
            }
            Self::Warning => "M10 3.8L17 16L3 16ZM10 8.4L10 11.8M10 13.7L10 13.8",
            Self::Download => "M10 3.6L10 12.6M6 8.8L10 12.8L14 8.8M4.4 16.2L15.6 16.2",
            Self::Menu => "M4 5.8L16 5.8M4 10L16 10M4 14.2L16 14.2",
            Self::Search => "O8.8 8.8 4.9M12.5 12.5L16.2 16.2",
            Self::Globe => {
                "O10 10 6.6M3.4 10L16.6 10M10 3.4C6.4 7.2 6.4 12.8 10 16.6C13.6 12.8 13.6 7.2 10 3.4"
            }
            Self::File => {
                "M5.5 3.5L11.3 3.5L14.5 6.7L14.5 16.5L5.5 16.5ZM11.3 3.5L11.3 6.7L14.5 6.7"
            }
            Self::Info => "O10 10 6.6M10 9.3L10 13.4M10 6.6L10 6.7",
            Self::Clock => "O10 10 6.6M10 6.2L10 10L12.8 11.6",
            Self::Up => "M5 12.4L10 7.4L15 12.4",
            Self::Down => "M5 7.6L10 12.6L15 7.6",
            Self::Copy => "M7.5 7.5L16 7.5L16 16L7.5 16ZM12.5 7.5L12.5 4L4 4L4 12.5L7.5 12.5",
            Self::Open => {
                "M8 4.5L4.5 4.5L4.5 15.5L15.5 15.5L15.5 12M11.5 4.5L15.5 4.5L15.5 8.5M15.5 4.5L9.5 10.5"
            }
            Self::Folder => "M3.5 5L8 5L9.8 7L16.5 7L16.5 15.5L3.5 15.5Z",
        }
    }

    fn outline(self) -> Path {
        let mut out = Path::default();
        let data = self.data();
        let starts: Vec<usize> = data
            .char_indices()
            .filter(|c| c.1.is_ascii_alphabetic())
            .map(|c| c.0)
            .collect();
        for (i, at) in starts.iter().enumerate() {
            let piece = &data[*at..starts.get(i + 1).copied().unwrap_or(data.len())];
            let n: Vec<f32> = piece[1..]
                .split_ascii_whitespace()
                .filter_map(|n| n.parse().ok())
                .collect();
            let p = |i: usize| Point {
                x: n[i],
                y: n[i + 1],
            };
            match (&piece[..1], n.len()) {
                ("M", 2) => out.move_to(n[0], n[1]),
                ("L", 2) => out.line_to(n[0], n[1]),
                ("C", 6) => out.cubic_to(p(0), p(2), p(4)),
                ("O", 3) => out
                    .segments
                    .extend(Path::ellipse(p(0), n[2], n[2]).segments),
                _ => out.close(),
            }
        }
        out
    }

    /// Ready to be filled, inside `place`. `solid` also fills what it surrounds.
    pub fn path(self, place: Rect, solid: bool) -> Path {
        let k = place.width / 20.0;
        let line = Stroke {
            width: 1.5,
            cap: Cap::Round,
            join: Join::Round,
            ..Stroke::default()
        };
        let outline = self.outline();
        let mut out = outline.stroke(&line, 4.0);
        if solid {
            out.segments.extend(outline.segments);
        }
        out.transformed(&Transform([k, 0.0, 0.0, k, place.x, place.y]))
    }
}
