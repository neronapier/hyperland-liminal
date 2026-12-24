//! `image`: finds regions, quiet places and text colours in an image.
use crate::{
    cli::{Args, Command, flag, opt},
    graphics::{
        image_ops::{self, Img, Part},
        regions::{self, Rect},
    },
    util::*,
};
use image::DynamicImage;
use std::{collections::HashMap, io::Read, path::Path};

pub const COMMANDS: &[Command] = &[
    Command {
        name: "image regions",
        about: "Encuentra las zonas que se distinguen en una captura, en JSON",
        options: &[
            opt(&["-i", "--image"], "<archivo>", "imagen (obligatoria)"),
            flag(&["--hyprctl"], "imprime las zonas como las ventanas de hyprctl"),
            flag(&["--single"], "solo la mayor"),
            flag(&["--quality"], "busca más a fondo, más despacio"),
            opt(&["--min-width"], "<n>", "ancho mínimo (200)"),
            opt(&["--min-height"], "<n>", "alto mínimo (100)"),
            opt(&["--max-width"], "<n>", "ancho máximo"),
            opt(&["--max-height"], "<n>", "alto máximo"),
            opt(&["--k"], "<n>", "tamaño de partida de los segmentos (3000)"),
            opt(&["--min-size"], "<n>", "aumento de --k en cada pasada (50)"),
            opt(&["--sigma"], "<n>", "desenfoque previo (0.6)"),
            opt(&["--resize-factor"], "<0-1>", "reducción previa (0.1)"),
            opt(&["-do", "--debug-output"], "<archivo>", "guarda la imagen con las zonas dibujadas"),
        ],
        needs: &["magick"],
        run: find_regions,
        ..Command::BASE
    },
    Command {
        name: "image least-busy",
        args: "<imagen>",
        about: "Encuentra la zona más despejada de un fondo, en JSON",
        options: &[
            opt(&["--width"], "<n>", "ancho de la zona (300)"),
            opt(&["--height"], "<n>", "alto de la zona (200)"),
            opt(&["--screen-width"], "<n>", "ancho de la pantalla (1920)"),
            opt(&["--screen-height"], "<n>", "alto de la pantalla (1080)"),
            opt(&["--screen-mode"], "<fill|fit>", "cómo se ajusta el fondo a la pantalla (fill)"),
            opt(&["--horizontal-padding", "-hp"], "<n>", "margen a los lados (50)"),
            opt(&["--vertical-padding", "-vp"], "<n>", "margen arriba y abajo (50)"),
            opt(&["--stride"], "<n>", "distancia entre los lugares que se prueban (10)"),
            flag(&["--busiest"], "la zona más cargada en lugar de la más despejada"),
            flag(&["-l", "--largest-region"], "la zona más grande por debajo de --variance-threshold"),
            opt(&["-t", "--variance-threshold"], "<n>", "varianza máxima con --largest-region (1000)"),
            opt(&["--aspect-ratio"], "<n>", "proporción con --largest-region (1.78)"),
            flag(&["-v", "--visual-output"], "guarda output.png con la zona dibujada"),
            flag(&["--verbose"], "explica las medidas"),
        ],
        needs: &["magick"],
        run: least_busy,
        ..Command::BASE
    },
    Command {
        name: "image text-color",
        args: "[imagen] [x,y,ancho,alto]",
        about: "Color del fondo y del texto de una zona de una imagen, o de la que llega por la entrada estándar, en JSON",
        run: |a| {
            if let Some(file) = a.arg(0) {
                let whole = image_ops::open(Path::new(file))?;
                println!("{}", text_color(&a.arg(1).map_or(Ok(whole.clone()), |zone| super::shot::cut(&whole, zone))?));
                return Ok(0);
            }
            let mut bytes = Vec::new();
            std::io::stdin().read_to_end(&mut bytes).map_err(|e| e.to_string())?;
            println!("{}", image_ops::from_bytes(&bytes).map(|i| text_color(&i)).ok_or("la imagen no se puede leer")?);
            Ok(0)
        },
        ..Command::BASE
    },
];

pub fn hex(c: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
}

fn find_regions(a: Args) -> Res<i32> {
    let (single, quality, hyprctl) = (a.flag("--single"), a.flag("--quality"), a.flag("--hyprctl"));
    let path = a.value("--image").ok_or("falta --image")?;
    let min = (a.number("--min-width", 200)?, a.number("--min-height", 100)?);
    let max: (i32, i32) = (a.number("--max-width", i32::MAX)?, a.number("--max-height", i32::MAX)?);
    let k = a.number("--k", 3000)?;
    // The old tool passed "min size" where OpenCV expects the increment of k; the defaults rely on it.
    let step = a.number("--min-size", 50)?;
    let sigma: f64 = a.number("--sigma", 0.6)?;
    let factor: f64 = a.number("--resize-factor", 0.1)?;
    if !(factor > 0.0 && factor <= 1.0) {
        return Err("--resize-factor debe estar entre 0 y 1".into());
    }

    let mut img = Img::rgb(&image_ops::open(Path::new(path))?);
    let side = |v: usize| ((v as f64 * factor) as usize).max(1);
    let small = if factor == 1.0 { img.clone() } else { img.resize_area(side(img.w), side(img.h)) };
    let full = |v: i32| (v as f64 / factor) as i32;
    let (w, h) = (img.w as i32, img.h as i32);
    let found = regions::search(&small, k, step, if sigma > 0.0 { sigma } else { 0.001 }, quality)
        .into_iter()
        .map(|r| Rect { x: full(r.x), y: full(r.y), w: full(r.w), h: full(r.h) })
        .filter(|r| *r != Rect { x: 0, y: 0, w, h })
        .filter(|r| r.w > min.0 && r.h > min.1 && r.w < max.0 && r.h < max.1)
        .collect();
    let mut found = regions::dedup(found);
    if single {
        found.truncate(1);
    }
    let list: Vec<String> = found
        .iter()
        .map(|r| {
            if hyprctl {
                format!(r#"{{"at": [{}, {}], "size": [{}, {}]}}"#, r.x, r.y, r.w, r.h)
            } else {
                format!(r#"{{"x": {}, "y": {}, "width": {}, "height": {}}}"#, r.x, r.y, r.w, r.h)
            }
        })
        .collect();
    println!("[{}]", list.join(", "));
    if let Some(out) = a.value("--debug-output") {
        for r in &found {
            img.outline(r.x as usize, r.y as usize, r.w as usize + 1, r.h as usize + 1, 2, [255, 0, 0]);
        }
        img.save(Path::new(out))?;
    }
    Ok(0)
}

/// Image scaled to the screen; `part` is what the screen shows.
struct View {
    img: Img,
    w: usize,
    h: usize,
    part: Part,
}

impl View {
    fn new(img: Img, screen: (usize, usize), fit: bool) -> Self {
        let (sw, sh) = (screen.0 as f64 / img.w as f64, screen.1 as f64 / img.h as f64);
        let scale = if fit { sw.min(sh) } else { sw.max(sh) };
        let w = ((img.w as f64 * scale) as usize).max(1);
        let h = ((img.h as f64 * scale) as usize).max(1);
        let (x, y) = (w.saturating_sub(screen.0) / 2, h.saturating_sub(screen.1) / 2);
        Self { img, w, h, part: Part { x, y, w: screen.0.min(w - x), h: screen.1.min(h - y) } }
    }

    /// Pixels of a region of the visible part.
    fn pixels(&self, r: Part) -> Img {
        let (x, y) = (r.x.min(self.part.w - 1), r.y.min(self.part.h - 1));
        let (w, h) = (r.w.clamp(1, self.part.w - x), r.h.clamp(1, self.part.h - y));
        self.img.resize_lanczos4(self.w, self.h, Part { x: self.part.x + x, y: self.part.y + y, w, h })
    }
}

/// Sums of every rectangle from the origin, to get the variance of any region at once.
struct Integral {
    w: usize,
    h: usize,
    sums: Vec<(u64, u64)>,
}

impl Integral {
    fn new(gray: &Img) -> Self {
        let row = gray.w + 1;
        let mut sums = vec![(0, 0); row * (gray.h + 1)];
        for y in 0..gray.h {
            let mut line = (0, 0);
            for x in 0..gray.w {
                let v = gray.px[y * gray.w + x] as u64;
                line = (line.0 + v, line.1 + v * v);
                let up = sums[y * row + x + 1];
                sums[(y + 1) * row + x + 1] = (up.0 + line.0, up.1 + line.1);
            }
        }
        Self { w: gray.w, h: gray.h, sums }
    }

    fn variance(&self, x: usize, y: usize, w: usize, h: usize) -> f64 {
        let at = |x: usize, y: usize| self.sums[y * (self.w + 1) + x];
        let (a, b, c, d) = (at(x, y), at(x + w, y), at(x, y + h), at(x + w, y + h));
        let area = (w * h) as f64;
        let mean = (d.0 + a.0 - b.0 - c.0) as f64 / area;
        (d.1 + a.1 - b.1 - c.1) as f64 / area - mean * mean
    }
}

struct Search {
    stride: usize,
    pad: (usize, usize),
}

impl Search {
    /// Quietest (or busiest) place for a region of this size.
    fn place(&self, sums: &Integral, w: usize, h: usize, busiest: bool) -> (usize, usize, f64) {
        let (px, py) = self.pad;
        let (w, h) = (w.clamp(1, sums.w - 2 * px), h.clamp(1, sums.h - 2 * py));
        let mut best = (px, py, None);
        // The range goes one pixel into the padding when it fits, as it always did.
        for y in (py..=sums.h - h - py + 1).step_by(self.stride).filter(|y| y + h <= sums.h) {
            for x in (px..=sums.w - w - px + 1).step_by(self.stride).filter(|x| x + w <= sums.w) {
                let v = sums.variance(x, y, w, h);
                if best.2.is_none_or(|b| if busiest { v > b } else { v < b }) {
                    best = (x, y, Some(v));
                }
            }
        }
        (best.0, best.1, best.2.unwrap_or_default())
    }

    /// Largest region with this aspect ratio and a variance under the limit.
    fn largest(&self, sums: &Integral, limit: f64, ratio: f64) -> Option<(Part, f64)> {
        let (px, py) = self.pad;
        let (ew, eh) = (sums.w - 2 * px, sums.h - 2 * py);
        let mut hi = if ratio >= 1.0 { eh.min((ew as f64 / ratio) as usize) } else { ew.min((eh as f64 * ratio) as usize) };
        let mut lo = if hi < 10 { 1 } else { 10 };
        hi = hi.max(1);
        let mut best = None;
        while lo <= hi {
            let mid = (lo + hi) / 2;
            let long = |v: f64| v.round_ties_even() as usize;
            let (w, h) = if ratio >= 1.0 { (long(mid as f64 * ratio), mid) } else { (mid, long(mid as f64 / ratio)) };
            let found = (w <= ew && h <= eh)
                .then(|| {
                    (py..=sums.h - h - py).step_by(self.stride).find_map(|y| {
                        (px..=sums.w - w - px).step_by(self.stride).find_map(|x| {
                            let v = sums.variance(x, y, w, h);
                            (v <= limit).then_some((Part { x, y, w, h }, v))
                        })
                    })
                })
                .flatten();
            if found.is_some() {
                best = found;
                lo = mid + 1;
            } else {
                hi = mid - 1;
            }
        }
        best
    }
}

fn least_busy(a: Args) -> Res<i32> {
    let (visual, verbose) = (a.flag("-v"), a.flag("--verbose"));
    let (largest, busiest) = (a.flag("-l"), a.flag("--busiest"));
    let (width, height): (usize, usize) = (a.number("--width", 300)?, a.number("--height", 200)?);
    let screen: (usize, usize) = (a.number("--screen-width", 1920)?, a.number("--screen-height", 1080)?);
    let stride = a.number("--stride", 10usize)?.max(1);
    let mode = a.value("--screen-mode").unwrap_or("fill");
    let limit: f64 = a.number("-t", 1000.0)?;
    let ratio: f64 = a.number("--aspect-ratio", 1.78)?;
    let pad: (usize, usize) = (a.number("--horizontal-padding", 50)?, a.number("--vertical-padding", 50)?);
    let path = Path::new(&a.rest[0]);
    if !["fill", "fit"].contains(&mode) {
        return Err("--screen-mode debe ser fill o fit".into());
    }
    if screen.0 == 0 || screen.1 == 0 || ratio.is_nan() || ratio <= 0.0 {
        return Err("la pantalla y la proporción deben ser mayores que cero".into());
    }

    let view = View::new(Img::rgb(&image_ops::open(path)?), screen, mode == "fit");
    let Part { w: vw, h: vh, .. } = view.part;
    if verbose {
        eprintln!("imagen {}x{} escalada a {}x{}, visible {vw}x{vh}", view.img.w, view.img.h, view.w, view.h);
    }
    let png = std::fs::File::open(path).is_ok_and(|mut f| {
        let mut magic = [0; 4];
        f.read_exact(&mut magic).is_ok() && magic == *b"\x89PNG"
    });
    let gray =
        View { img: if png { view.img.gray_png() } else { view.img.gray() }, ..view }.pixels(Part { x: 0, y: 0, w: vw, h: vh });
    let sums = Integral::new(&gray);
    let search = Search {
        stride,
        pad: if pad.0 * 2 >= vw || pad.1 * 2 >= vh { (pad.0.min((vw - 1) / 2), pad.1.min((vh - 1) / 2)) } else { pad },
    };

    let (r, variance) = if largest {
        match search.largest(&sums, limit.max(0.0), ratio) {
            Some(r) => r,
            None => {
                println!(r#"{{"error": "No region found under the threshold."}}"#);
                return Ok(0);
            }
        }
    } else {
        let (x, y, v) = search.place(&sums, width, height, busiest);
        (Part { x, y, w: width, h: height }, v)
    };
    let color = dominant(&view.pixels(r));
    println!(
        r#"{{"center_x": {}, "center_y": {}, "width": {}, "height": {}, "variance": {}, "dominant_color": "{}"}}"#,
        r.x + r.w / 2,
        r.y + r.h / 2,
        r.w,
        r.h,
        serde_json::json!(variance),
        hex(color)
    );
    if visual {
        let mut img = view.pixels(Part { x: 0, y: 0, w: vw, h: vh });
        img.outline(r.x, r.y, r.w, r.h, 3, [255, 0, 0]);
        img.save(Path::new("output.png"))?;
    }
    Ok(0)
}

/// Centre of the largest of three k-means clusters, ignoring almost black pixels.
fn dominant(img: &Img) -> [u8; 3] {
    let mut count: HashMap<[u8; 3], f64> = HashMap::new();
    for p in img.px.as_chunks::<3>().0.iter() {
        *count.entry([p[0], p[1], p[2]]).or_default() += 1.0;
    }
    if count.keys().any(|c| c.iter().any(|&v| v > 10)) {
        count.retain(|c, _| c.iter().any(|&v| v > 10));
    }
    let mut points: Vec<([f64; 3], f64)> = count.into_iter().map(|(c, n)| (c.map(f64::from), n)).collect();
    points.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let dist = |a: &[f64; 3], b: &[f64; 3]| (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>();
    let nearest = |p: &[f64; 3], centers: &[[f64; 3]]| {
        let d = centers.iter().map(|c| dist(p, c)).enumerate();
        d.min_by(|a, b| a.1.total_cmp(&b.1)).unwrap()
    };
    // Fixed seed: the same image must always give the same colour.
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    let mut best = (f64::MAX, [0.0; 3]);
    for _ in 0..10 {
        let mut centers: Vec<[f64; 3]> = Vec::new();
        while centers.len() < points.len().min(3) {
            let weight = |p: &([f64; 3], f64)| if centers.is_empty() { p.1 } else { p.1 * nearest(&p.0, &centers).1 };
            let weights: Vec<f64> = points.iter().map(weight).collect();
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let mut left = weights.iter().sum::<f64>() * (seed >> 11) as f64 / (1u64 << 53) as f64;
            let i = weights.iter().position(|w| {
                left -= w;
                left < 0.0
            });
            centers.push(points[i.unwrap_or(points.len() - 1)].0);
        }
        for _ in 0..10 {
            let mut sums = vec![([0.0; 3], 0.0); centers.len()];
            let mut cost = 0.0;
            for (p, n) in &points {
                let (i, d) = nearest(p, &centers);
                (0..3).for_each(|c| sums[i].0[c] += p[c] * n);
                sums[i].1 += n;
                cost += d * n;
            }
            if cost < best.0 {
                let big = (0..centers.len()).max_by(|&a, &b| sums[a].1.total_cmp(&sums[b].1)).unwrap();
                best = (cost, centers[big]);
            }
            let next: Vec<[f64; 3]> =
                sums.iter().zip(&centers).map(|((s, n), c)| if *n > 0.0 { s.map(|v| v / n) } else { *c }).collect();
            let moved = next.iter().zip(&centers).map(|(a, b)| dist(a, b)).fold(0.0, f64::max);
            if moved <= 1e-6 {
                break;
            }
            centers = next;
        }
    }
    best.1.map(|v| v as u8)
}

/// Background (from the corners) and text colour (furthest from it) of a crop, as JSON.
fn text_color(img: &DynamicImage) -> String {
    let (background, text) = ground_and_text(img);
    format!(r#"{{"background": "{}", "text": "{}"}}"#, hex(background), hex(text))
}

/// The shade of the corners, and that of what differs the most from it.
pub fn ground_and_text(img: &DynamicImage) -> ([u8; 3], [u8; 3]) {
    let img = Img::rgb(img);
    let at = |x: usize, y: usize| &img.px[(y * img.w + x) * 3..][..3];
    let corners = [at(0, 0), at(img.w - 1, 0), at(0, img.h - 1), at(img.w - 1, img.h - 1)];
    let background = [0, 1, 2].map(|c| {
        let mut v = corners.map(|p| p[c] as u16);
        v.sort();
        ((v[1] + v[2]) / 2) as u8
    });
    let dist = |p: &[u8]| (0..3).map(|c| (p[c] as i32 - background[c] as i32).pow(2) as usize).sum::<usize>();
    let mut far = vec![0usize; 3 * 255 * 255 + 1];
    img.px.as_chunks::<3>().0.iter().for_each(|p| far[dist(p)] += 1);
    // 95th percentile of the distance, interpolated like NumPy.
    let pos = 0.95 * (img.w * img.h - 1) as f64;
    let (a, b) = (nth(&far, pos as usize) as f64, nth(&far, pos.ceil() as usize) as f64);
    let limit = a.sqrt() + (b.sqrt() - a.sqrt()) * pos.fract();
    let mut hist = vec![vec![0usize; 256]; 3];
    for p in img.px.as_chunks::<3>().0.iter().filter(|p| (dist(&p[..]) as f64).sqrt() >= limit) {
        (0..3).for_each(|c| hist[c][p[c] as usize] += 1);
    }
    let text = [0, 1, 2].map(|c| {
        let n: usize = hist[c].iter().sum();
        ((nth(&hist[c], (n - 1) / 2) + nth(&hist[c], n / 2)) / 2) as u8
    });
    (background, text)
}

/// Value at position `n` of the sorted data behind a histogram.
fn nth(hist: &[usize], n: usize) -> usize {
    let mut seen = 0;
    hist.iter()
        .position(|c| {
            seen += c;
            seen > n
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(w: usize, h: usize, f: impl Fn(usize, usize) -> [u8; 3]) -> Img {
        Img { w, h, c: 3, px: (0..w * h).flat_map(|i| f(i % w, i / w)).collect() }
    }

    #[test]
    fn quiet_place() {
        // Noise everywhere but in a flat square at (60, 20).
        let i = img(
            120,
            80,
            |x, y| if (60..90).contains(&x) && (20..50).contains(&y) { [90; 3] } else { [(x * 37 + y * 91) as u8; 3] },
        );
        let s = Search { stride: 5, pad: (5, 5) };
        let sums = Integral::new(&i.gray());
        assert_eq!(s.place(&sums, 30, 30, false), (60, 20, 0.0));
        assert_eq!(s.largest(&sums, 0.0, 1.0).unwrap().0, Part { x: 60, y: 20, w: 30, h: 30 });
        // Larger than the image: clamped, no overflow.
        assert_eq!(s.place(&sums, 500, 500, true).0, 5);
    }

    #[test]
    fn main_colour() {
        assert_eq!(dominant(&img(10, 10, |x, _| if x < 7 { [200, 10, 20] } else { [0, 0, 255] })), [200, 10, 20]);
        assert_eq!(dominant(&img(1, 1, |_, _| [0; 3])), [0; 3]);
    }
}
