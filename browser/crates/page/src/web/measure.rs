//! Sizes and places of the elements, and scrolling from script.
use super::core::{Call, Data, Obj, Table, class, make, members, option};
use crate::{
    state::{State, tag},
    world::World,
};
use lb_dom::NodeId;
use lb_gfx::{Point, Rect};
use lb_js::{Cx, JsResult, Object, Value};
use std::rc::Rc;

pub fn rect_object(cx: &mut Cx, w: &Rc<World>, r: Rect) -> JsResult<Object> {
    let o = make(cx, w, "DOMRect", Data::Plain)?;
    let v = |x: f32| Value::number(f64::from(x));
    if let Some(d) = cx.host_mut::<Obj>(o) {
        d.fields = vec![
            ("x", v(r.x)),
            ("y", v(r.y)),
            ("width", v(r.width)),
            ("height", v(r.height)),
        ];
    }
    Ok(o)
}

pub fn bounding(c: &mut Call) -> JsResult<Object> {
    let n = c.node()?;
    let r = {
        let mut s = c.s();
        s.relayout();
        s.layout.bounding_rect(&s.scroll, n).unwrap_or_default()
    };
    rect_object(c.cx, &c.w, r)
}

pub fn rects(c: &mut Call) -> JsResult<Vec<Object>> {
    let n = c.node()?;
    let all = {
        let mut s = c.s();
        s.relayout();
        s.layout.rects(&s.scroll, n)
    };
    all.into_iter()
        .map(|r| rect_object(c.cx, &c.w, r))
        .collect()
}

/// The element that scrolls the page: `None` for whoever it is, as the window does it.
fn scroller(s: &State, n: NodeId) -> Option<Option<NodeId>> {
    let quirks = s.doc.quirks == lb_dom::QuirksMode::Quirks;
    let page = if quirks {
        s.body()
    } else {
        s.document_element()
    };
    if Some(n) == page {
        return Some(None);
    }
    s.layout.metrics(n).map(|_| Some(n))
}

pub fn metric(c: &mut Call, what: &str) -> JsResult<f32> {
    let n = c.node()?;
    let mut s = c.s();
    s.relayout();
    let page = scroller(&s, n) == Some(None);
    let Some(m) = s.layout.metrics(n) else {
        return Ok(0.0);
    };
    let view = s.viewport();
    let from = m
        .offset_parent
        .filter(|p| tag(&s.doc, *p) != "body")
        .and_then(|p| s.layout.metrics(p))
        .map_or((0.0, 0.0), |p| {
            (
                p.border.x + p.border_widths[3],
                p.border.y + p.border_widths[0],
            )
        });
    Ok(match what {
        "offsetWidth" => m.border.width,
        "offsetHeight" => m.border.height,
        "offsetLeft" => m.border.x - from.0,
        "offsetTop" => m.border.y - from.1,
        "clientWidth" if page => view.width,
        "clientHeight" if page => view.height,
        "clientWidth" => m.client.width,
        "clientHeight" => m.client.height,
        "clientLeft" => m.border_widths[3],
        "clientTop" => m.border_widths[0],
        "scrollWidth" if page => s.layout.page_size().width.max(view.width),
        "scrollHeight" if page => s.layout.page_size().height.max(view.height),
        "scrollWidth" => m.scroll.width,
        _ => m.scroll.height,
    }
    .round())
}

pub fn scroll_of(c: &mut Call, x: bool) -> JsResult<f32> {
    let n = c.node()?;
    let mut s = c.s();
    s.relayout();
    let p = scroller(&s, n).map(|n| s.scroll_of(n)).unwrap_or_default();
    Ok(if x { p.x } else { p.y })
}

/// Of the element, or of the page if it is `window`.
pub fn set_scroll(c: &mut Call, x: Option<f64>, y: Option<f64>, smooth: bool) -> JsResult<()> {
    let root = c.s().doc.root();
    let node = match c.obj()?.data {
        Data::Node(n) if n != root => Some(n),
        _ => None,
    };
    let moved = {
        let mut s = c.s();
        s.relayout();
        let to = match node {
            Some(n) => match scroller(&s, n) {
                Some(t) => t,
                None => return Ok(()),
            },
            None => None,
        };
        let old = s.scroll_of(to);
        let p = Point {
            x: x.map_or(old.x, |v| v as f32),
            y: y.map_or(old.y, |v| v as f32),
        };
        s.aim = None;
        if smooth {
            s.glide_to(to, p);
            None
        } else {
            s.glide = None;
            s.scroll_to(to, p).then_some(to)
        }
    };
    if let Some(n) = moved {
        // Listeners find out later, all at once.
        c.w.web.scrolled.borrow_mut().insert(n);
    }
    Ok(())
}

/// `scrollTo(x, y)`, `scrollTo({top, left, behavior})` and `scrollBy`.
pub fn scroll_call(c: &mut Call, by: bool) -> JsResult<()> {
    let (mut x, mut y, mut smooth) = (None, None, false);
    if c.arg(0).is_object() {
        for (name, to) in [("left", &mut x), ("top", &mut y)] {
            let v = option(c.cx, c.a.get(0), name)?;
            if !v.is_undefined() {
                *to = Some(c.cx.to_number(v)?).filter(|v| v.is_finite());
            }
        }
        smooth = c.option_str(0, "behavior")?.as_deref() == Some("smooth");
    } else if c.a.len() > 1 {
        x = Some(c.real(0)?);
        y = Some(c.real(1)?);
    }
    if by {
        let node = match c.obj()?.data {
            Data::Node(n) => Some(n),
            _ => None,
        };
        let now = {
            let mut s = c.s();
            s.relayout();
            let to = node.map_or(Some(None), |n| scroller(&s, n)).unwrap_or(None);
            s.scroll_of(to)
        };
        x = x.map(|v| v + f64::from(now.x));
        y = y.map(|v| v + f64::from(now.y));
    }
    set_scroll(c, x, y, smooth)
}

pub fn into_view(c: &mut Call) -> JsResult<()> {
    let n = c.node()?;
    let block = if c.arg(0).is_object() {
        c.option_str(0, "block")?.unwrap_or_else(|| "start".into())
    } else if c.arg(0) == Value::FALSE {
        "end".into()
    } else {
        "start".into()
    };
    let smooth = c.option_str(0, "behavior")?.as_deref() == Some("smooth");
    let mut s = c.s();
    s.relayout();
    if block == "nearest" {
        s.show(n);
        return Ok(());
    }
    // First whatever scrolls around it, and then the page.
    let around: Vec<NodeId> = s
        .doc
        .ancestors(n)
        .filter(|a| s.scrollers.contains(a))
        .collect();
    for to in around.into_iter().map(Some).chain([None]) {
        let Some(r) = s.layout.bounding_rect(&s.scroll, n) else {
            return Ok(());
        };
        let view = match to {
            Some(a) => s.layout.bounding_rect(&s.scroll, a).unwrap_or_default(),
            None => Rect::new(0.0, 0.0, s.viewport().width, s.viewport().height),
        };
        let gap = s
            .engine
            .styles()
            .get(n)
            .map_or(0.0, |s| s.layout.scroll_margin.top.resolve(0.0));
        let by = match block.as_str() {
            "center" => r.y + r.height / 2.0 - view.y - view.height / 2.0,
            "end" => r.y + r.height - view.y - view.height,
            _ => r.y - view.y - gap,
        };
        let old = s.scroll_of(to);
        let p = Point {
            x: old.x,
            y: old.y + by,
        };
        if smooth && to.is_none() {
            s.glide_to(to, p);
        } else {
            s.scroll_to(to, p);
        }
    }
    Ok(())
}

/// The elements at a point of the window, from the top one down.
pub fn from_point(c: &mut Call) -> JsResult<Vec<NodeId>> {
    let (x, y) = (c.real(0)? as f32, c.real(1)? as f32);
    let mut s = c.s();
    let v = s.viewport();
    if x < 0.0 || y < 0.0 || x > v.width || y > v.height {
        return Ok(vec![]);
    }
    let Some(h) = s.hit(Point { x, y }) else {
        return Ok(s.document_element().into_iter().collect());
    };
    let up = s
        .doc
        .ancestors(h.element)
        .filter(|a| s.doc.element(*a).is_some());
    Ok(std::iter::once(h.element).chain(up).collect())
}

pub fn classes(t: &mut Table) {
    class!(t, "DOMRectReadOnly", "", |c| {
        new 0 { rect_from(c, "DOMRectReadOnly")? }
        field "x", "y", "width", "height";
        get "left" { edge(c, "x", "width", false)? }
        get "right" { edge(c, "x", "width", true)? }
        get "top" { edge(c, "y", "height", false)? }
        get "bottom" { edge(c, "y", "height", true)? }
        fun "toJSON" 0 {
            let o = c.cx.new_object();
            for k in ["x", "y", "width", "height", "top", "right", "bottom", "left"] {
                let v = c.cx.get_str(c.me, k)?;
                c.cx.set_str(o, k, v)?;
            }
            o
        }
    });
    class!(t, "DOMRect", "DOMRectReadOnly", |c| { new 0 { rect_from(c, "DOMRect")? } });
    class!(t, "DOMPoint", "", |c| {
        new 0 {
            let v: Vec<f64> = (0..4).map(|i| c.real(i)).collect::<JsResult<_>>()?;
            let o = c.build("DOMPoint", Data::Plain)?;
            if let Some(d) = c.cx.host_mut::<Obj>(o) {
                d.fields = ["x", "y", "z", "w"].into_iter().zip(v.into_iter().map(Value::number)).collect();
            }
            o
        }
        field "x", "y", "z", "w";
    });
}

fn rect_from(c: &mut Call, class: &str) -> JsResult<Object> {
    let mut v = vec![];
    for i in 0..4 {
        v.push(Value::number(c.real(i)?));
    }
    let o = c.build(class, Data::Plain)?;
    if let Some(d) = c.cx.host_mut::<Obj>(o) {
        d.fields = ["x", "y", "width", "height"].into_iter().zip(v).collect();
    }
    Ok(o)
}

fn edge(c: &mut Call, at: &str, size: &str, far: bool) -> JsResult<f64> {
    let (a, b) = (c.field(at)?, c.field(size)?);
    let (a, b) = (c.cx.to_number(a)?, c.cx.to_number(b)?);
    Ok(if far { a.max(a + b) } else { a.min(a + b) })
}
