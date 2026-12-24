//! `<filter>`: what it says turned into the steps that drawing knows how to do.
use crate::{background::blend_named, svg};
use lb_css::{ComputedStyle, Styles};
use lb_dom::{Document, NodeId};
use lb_gfx::{
    Blend, Color, Composite, Graph, Input, MOST_STEPS, Noise, Op, Point, Primitive, Rect, Transform,
};
use std::{collections::HashMap, sync::Arc};

pub struct Around<'a> {
    pub d: &'a Document,
    pub styles: &'a Styles,
    /// Of what has the filter, in its coordinates.
    pub bounds: Rect,
    pub view: (f32, f32),
}

impl Around<'_> {
    fn name(&self, n: NodeId) -> &str {
        self.d.element(n).map_or("", |e| e.name.as_str())
    }

    /// `x`, `y`, `width` and `height`, with what they are if they are not written.
    fn area(&self, n: NodeId, boxed: bool, or: impl Fn(usize) -> f32) -> Rect {
        let b = self.bounds;
        let v = std::array::from_fn::<f32, 4, _>(|i| {
            let name = ["x", "y", "width", "height"][i];
            let (start, room, view) = match i {
                0 => (b.x, b.width, self.view.0),
                1 => (b.y, b.height, self.view.1),
                2 => (0.0, b.width, self.view.0),
                _ => (0.0, b.height, self.view.1),
            };
            let base = if boxed { 1.0 } else { view };
            let given = svg::attribute(self.d, n, name)
                .and_then(|v| svg::length(v, 16.0, Some(base)))
                .map(|v| if boxed { start + v * room } else { v });
            given.unwrap_or_else(|| or(i))
        });
        Rect::new(v[0], v[1], v[2], v[3])
    }

    /// `None` if there is something in it that is not known: it is better without a filter than with half of one.
    pub fn graph(&self, f: NodeId) -> Option<Graph> {
        if self.name(f) != "filter" {
            return None;
        }
        let is = |n: NodeId, name: &str, v: &str| svg::attribute(self.d, n, name) == Some(v);
        let boxed = !is(f, "filterUnits", "userSpaceOnUse");
        let b = if boxed {
            self.bounds
        } else {
            Rect::new(0.0, 0.0, self.view.0, self.view.1)
        };
        let usual = [
            b.x - b.width * 0.1,
            b.y - b.height * 0.1,
            b.width * 1.2,
            b.height * 1.2,
        ];
        let region = self.area(f, boxed, |i| usual[i]);
        let boxed = is(f, "primitiveUnits", "objectBoundingBox");
        let mut out = Builder {
            steps: vec![],
            names: HashMap::new(),
            private: vec![],
        };
        for k in self.d.children(f) {
            let name = self.name(k);
            if !name.starts_with("fe") {
                continue;
            }
            if out.steps.len() + 6 > MOST_STEPS {
                return None;
            }
            let own = ["x", "y", "width", "height"]
                .iter()
                .any(|a| svg::attribute(self.d, k, a).is_some());
            let whole = [region.x, region.y, region.width, region.height];
            let own = own.then(|| self.area(k, boxed, |i| whole[i]));
            self.step(k, name, &mut out, own, linear(self.d, f, k), boxed, region)?;
            let color = |s: &Arc<ComputedStyle>| s.shape.flood_color == lb_css::Color::CURRENT;
            let own =
                matches!(name, "feFlood" | "feDropShadow") && self.styles.get(k).is_some_and(color);
            for i in out.private.len()..out.steps.len() {
                let of =
                    |k: &Input| matches!(k, Input::Step(k) if out.private.get(*k) == Some(&true));
                let private = own || out.steps[i].inputs.iter().any(of);
                out.private.push(private);
            }
            if let Some(r) = svg::attribute(self.d, k, "result") {
                out.names.insert(r.trim(), out.steps.len() - 1);
            }
        }
        Some(Graph {
            steps: out.steps,
            region,
            to_user: Transform::default(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn step<'a>(
        &'a self,
        k: NodeId,
        name: &str,
        out: &mut Builder<'a>,
        region: Option<Rect>,
        linear: bool,
        boxed: bool,
        whole: Rect,
    ) -> Option<()> {
        let get = |a: &str| svg::attribute(self.d, k, a);
        let list = |a: &str| get(a).map_or(vec![], svg::numbers);
        let one = |a: &str, or: f32| list(a).first().copied().unwrap_or(or);
        let two = |a: &str, or: f32| {
            let v = list(a);
            let x = v.first().copied().unwrap_or(or);
            (x, v.get(1).copied().unwrap_or(x))
        };
        let (kx, ky) = if boxed {
            (self.bounds.width, self.bounds.height)
        } else {
            (1.0, 1.0)
        };
        let style = self.styles.get(k);
        let flood = |s: Option<&Arc<ComputedStyle>>| {
            s.map_or(Color::BLACK, |s| {
                let mut c = crate::background::col(s.color(&s.shape.flood_color));
                c.a *= s.shape.flood_opacity;
                c
            })
        };
        let first = out.input(get("in"));
        let mut put = |op: Op, inputs: Vec<Input>| {
            out.steps.push(Primitive {
                op,
                inputs,
                region,
                linear,
            });
            Input::Step(out.steps.len() - 1)
        };
        match name {
            "feFlood" => {
                put(Op::Flood(flood(style)), vec![]);
            }
            "feGaussianBlur" => {
                let (x, y) = two("stdDeviation", 0.0);
                let of = |v: f32, k: f32| (v * k).max(0.0);
                let bad = x < 0.0 || y < 0.0;
                let op = if bad {
                    Op::Blur(0.0, 0.0)
                } else {
                    Op::Blur(of(x, kx), of(y, ky))
                };
                put(op, vec![first]);
            }
            "feOffset" => {
                let by = Point {
                    x: one("dx", 0.0) * kx,
                    y: one("dy", 0.0) * ky,
                };
                put(Op::Offset(by), vec![first]);
            }
            "feDropShadow" => {
                let (x, y) = two("stdDeviation", 2.0);
                let by = Point {
                    x: one("dx", 2.0) * kx,
                    y: one("dy", 2.0) * ky,
                };
                let blurred = put(Op::Blur((x * kx).max(0.0), (y * ky).max(0.0)), vec![first]);
                let moved = put(Op::Offset(by), vec![blurred]);
                let color = put(Op::Flood(flood(style)), vec![]);
                let shade = put(Op::Composite(Composite::In), vec![color, moved]);
                put(Op::Merge, vec![shade, first]);
            }
            "feColorMatrix" => {
                let v = list("values");
                let m = match get("type").unwrap_or("matrix") {
                    "saturate" => {
                        let s = v.first().copied().unwrap_or(1.0);
                        crate::background::saturate(s)
                    }
                    "hueRotate" => crate::background::hue_rotate(v.first().copied().unwrap_or(0.0)),
                    "luminanceToAlpha" => {
                        let mut m = [0.0; 20];
                        m[15..18].copy_from_slice(&[0.2125, 0.7154, 0.0721]);
                        m
                    }
                    _ => v.try_into().unwrap_or(crate::background::SAME),
                };
                put(Op::Matrix(m), vec![first]);
            }
            "feComponentTransfer" => {
                put(Op::Transfer(Arc::new(self.transfer(k))), vec![first]);
            }
            "feMerge" => {
                let nodes: Vec<_> = (self.d.children(k))
                    .filter(|n| self.name(*n) == "feMergeNode")
                    .take(MOST_STEPS)
                    .collect();
                let mut inputs = vec![];
                for n in nodes {
                    inputs.push(out.input(svg::attribute(self.d, n, "in")));
                }
                out.steps.push(Primitive {
                    op: Op::Merge,
                    inputs,
                    region,
                    linear,
                });
            }
            "feBlend" => {
                let mode = blend_named(get("mode").unwrap_or("normal")).unwrap_or(Blend::Normal);
                let second = out.input(get("in2"));
                out.steps.push(Primitive {
                    op: Op::Blend(mode),
                    inputs: vec![first, second],
                    region,
                    linear,
                });
            }
            "feComposite" => {
                let how = match get("operator").unwrap_or("over") {
                    "in" => Composite::In,
                    "out" => Composite::Out,
                    "atop" => Composite::Atop,
                    "xor" => Composite::Xor,
                    "lighter" => Composite::Lighter,
                    "arithmetic" => {
                        Composite::Arithmetic(["k1", "k2", "k3", "k4"].map(|k| one(k, 0.0)))
                    }
                    _ => Composite::Over,
                };
                let second = out.input(get("in2"));
                out.steps.push(Primitive {
                    op: Op::Composite(how),
                    inputs: vec![first, second],
                    region,
                    linear,
                });
            }
            "feMorphology" => {
                let (x, y) = two("radius", 0.0);
                let grow = get("operator") == Some("dilate");
                let (x, y) = if x < 0.0 || y < 0.0 {
                    (0.0, 0.0)
                } else {
                    (x * kx, y * ky)
                };
                put(Op::Morphology { grow, x, y }, vec![first]);
            }
            "feTurbulence" => {
                let base = two("baseFrequency", 0.0);
                let base = if base.0 < 0.0 || base.1 < 0.0 {
                    (0.0, 0.0)
                } else {
                    base
                };
                let noise = Noise::new(
                    one("seed", 0.0),
                    base,
                    one("numOctaves", 1.0).clamp(0.0, 9.0) as u32,
                    get("type") == Some("fractalNoise"),
                    (get("stitchTiles") == Some("stitch")).then(|| region.unwrap_or(whole)),
                    linear,
                );
                put(Op::Turbulence(Arc::new(noise)), vec![]);
            }
            "feTile" => {
                let of = match first {
                    Input::Step(i) => out.steps.get(i).and_then(|s| s.region),
                    _ => None,
                };
                out.steps.push(Primitive {
                    op: Op::Tile(of.unwrap_or(whole)),
                    inputs: vec![first],
                    region,
                    linear,
                });
            }
            "feDisplacementMap" => {
                let channel = |a: &str| match get(a) {
                    Some("R") => 0,
                    Some("G") => 1,
                    Some("B") => 2,
                    _ => 3,
                };
                let second = out.input(get("in2"));
                let private = |i: usize| out.private.get(i) == Some(&true);
                let scale = match second {
                    Input::Step(i) if private(i) => 0.0,
                    _ => one("scale", 0.0),
                };
                out.steps.push(Primitive {
                    op: Op::Displace {
                        by: Point {
                            x: scale * kx,
                            y: scale * ky,
                        },
                        x: channel("xChannelSelector"),
                        y: channel("yChannelSelector"),
                    },
                    inputs: vec![first, second],
                    region,
                    linear,
                });
            }
            _ => return None,
        }
        Some(())
    }

    fn transfer(&self, k: NodeId) -> [[u8; 256]; 4] {
        let mut out = [std::array::from_fn(|i| i as u8); 4];
        for n in self.d.children(k) {
            let Some(at) = (["feFuncR", "feFuncG", "feFuncB", "feFuncA"].iter())
                .position(|x| *x == self.name(n))
            else {
                continue;
            };
            let get = |a: &str| svg::attribute(self.d, n, a);
            let one = |a: &str, or: f32| {
                get(a)
                    .and_then(|v| svg::numbers(v).first().copied())
                    .unwrap_or(or)
            };
            let table = get("tableValues").map_or(vec![], svg::numbers);
            let last = table.len().saturating_sub(1);
            out[at] = std::array::from_fn(|i| {
                let c = i as f32 / 255.0;
                let v = match get("type").unwrap_or("identity") {
                    "table" if !table.is_empty() => {
                        let k = ((c * last as f32) as usize).min(last.saturating_sub(1));
                        let next = table.get(k + 1).copied().unwrap_or(table[k]);
                        table[k] + (c * last as f32 - k as f32) * (next - table[k])
                    }
                    "discrete" if !table.is_empty() => {
                        table[((c * table.len() as f32) as usize).min(last)]
                    }
                    "linear" => one("slope", 1.0) * c + one("intercept", 0.0),
                    "gamma" => {
                        one("amplitude", 1.0) * c.powf(one("exponent", 1.0)) + one("offset", 0.0)
                    }
                    _ => c,
                };
                (v.clamp(0.0, 1.0) * 255.0).round() as u8
            });
        }
        out
    }
}

/// `color-interpolation-filters`, that inherits.
fn linear(d: &Document, f: NodeId, k: NodeId) -> bool {
    const NAME: &str = "color-interpolation-filters";
    let of = |n: NodeId| {
        let in_style = svg::attribute(d, n, "style").and_then(|s| {
            let (_, rest) = s.split_once(NAME)?;
            rest.trim_start().strip_prefix(':')?.split(';').next()
        });
        let v = in_style.or_else(|| svg::attribute(d, n, NAME))?.trim();
        (!v.eq_ignore_ascii_case("inherit")).then(|| !v.eq_ignore_ascii_case("srgb"))
    };
    let around = d.ancestors(f).take(16);
    [k, f]
        .into_iter()
        .chain(around)
        .find_map(of)
        .unwrap_or(true)
}

struct Builder<'a> {
    steps: Vec<Primitive>,
    names: HashMap<&'a str, usize>,
    /// Those that let `currentcolor` be known, that could be that of a visited link.
    private: Vec<bool>,
}

impl Builder<'_> {
    fn input(&self, name: Option<&str>) -> Input {
        let last = || match self.steps.len() {
            0 => Input::Graphic,
            n => Input::Step(n - 1),
        };
        match name.map(str::trim) {
            Some("SourceGraphic") => Input::Graphic,
            Some("SourceAlpha") => Input::Alpha,
            Some(n) => self.names.get(n).map_or_else(last, |i| Input::Step(*i)),
            None => last(),
        }
    }
}
