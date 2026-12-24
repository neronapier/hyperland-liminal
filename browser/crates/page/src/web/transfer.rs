//! Files that come from outside, and what is dragged or copied: `FileList` and `DataTransfer`.
use super::{
    core::{Call, Data, Js, Obj, Table, class, members},
    net::{Net, net},
};
use crate::{events::Clip, protocol::PickedFile, wire::Blob};
use lb_dom::NodeId;
use lb_js::{JsResult, Object, PropKey, Value};

/// As many as a page can put together by itself.
const MAX: usize = 1000;

fn clip_kind(k: &str) -> String {
    match k.to_ascii_lowercase().as_str() {
        "text" => "text/plain".into(),
        "url" => "text/uri-list".into(),
        k => k.into(),
    }
}

impl Call<'_> {
    fn clip(&mut self) -> JsResult<Clip> {
        match &self.obj()?.data {
            Data::Clip(d) => Ok(d.clone()),
            _ => Err(self.cx.type_error("Illegal invocation")),
        }
    }

    /// A list with these files, that are already objects.
    fn list_of(&mut self, class: &str, all: Vec<Value>) -> JsResult<Object> {
        let o = self.make(class, Data::Plain)?;
        if let Some(d) = self.cx.host_mut::<Obj>(o) {
            d.set_field("length", Value::number(all.len() as f64));
        }
        for (i, v) in all.into_iter().enumerate() {
            self.cx.set(o, PropKey::Index(i as u32), v)?;
        }
        Ok(o)
    }

    /// What is in a list like those.
    fn listed(&mut self, list: Object) -> JsResult<Vec<Value>> {
        let length = self.cx.host::<Obj>(list).and_then(|o| o.field("length"));
        let n = length.and_then(|v| v.as_number()).unwrap_or(0.0) as u32;
        (0..n)
            .map(|i| self.cx.get(list, PropKey::Index(i)))
            .collect()
    }

    /// `input.files`: the same list while the files are the same.
    pub fn files_of(&mut self, n: NodeId) -> JsResult<Object> {
        let files = self.s().files_of(n);
        let turn = Value::number(files.0 as f64);
        if let Some(l) = self.field("files")?.as_object()
            && self.field("files_turn")? == turn
        {
            return Ok(l);
        }
        let mut all = vec![];
        for f in files.1.iter() {
            all.push(self.file(f)?);
        }
        let l = self.list_of("FileList", all)?;
        self.set_field("files", l)?;
        self.set_field("files_turn", turn)?;
        Ok(l)
    }

    pub fn file(&mut self, f: &PickedFile) -> JsResult {
        let o = self.make(
            "File",
            Data::Net(Net::Blob {
                bytes: f.data.0.clone(),
                kind: f.kind.clone(),
            }),
        )?;
        let name = f.name.as_str().js(self.cx, &self.w)?;
        if let Some(d) = self.cx.host_mut::<Obj>(o) {
            d.fields = vec![
                ("name", name),
                ("lastModified", Value::number(f.modified as f64)),
            ];
        }
        Ok(o.into())
    }

    pub fn picked(&mut self, v: Value) -> JsResult<Option<PickedFile>> {
        let Some(Net::Blob { bytes, kind }) = net(self.cx, v) else {
            return Ok(None);
        };
        let (data, kind) = (Blob(bytes.clone()), kind.clone());
        let get = |cx: &lb_js::Cx, k| cx.host::<Obj>(v).and_then(|o| o.field(k));
        let Some(name) = get(self.cx, "name") else {
            return Ok(None);
        };
        let modified = get(self.cx, "lastModified").and_then(|m| m.as_number());
        Ok(Some(PickedFile {
            name: self.cx.to_rust_string(name)?,
            kind,
            modified: modified.unwrap_or(0.0).max(0.0) as u64,
            data,
        }))
    }

    /// `input.files = …`: from another field, or from a `DataTransfer`.
    pub fn set_files(&mut self) -> JsResult<()> {
        let n = self.node()?;
        let Some(l) = self.arg(0).as_object() else {
            return Ok(());
        };
        let mut files = vec![];
        for v in self.listed(l)? {
            files.extend(self.picked(v)?);
        }
        self.s().set_files(n, files);
        Ok(())
    }

    /// The files that a `DataTransfer` carries.
    fn carried(&mut self, of: Object) -> JsResult<Object> {
        if let Some(l) = self
            .cx
            .host::<Obj>(of)
            .and_then(|o| o.field("files"))
            .and_then(|l| l.as_object())
        {
            return Ok(l);
        }
        self.carry(of, vec![])
    }

    fn carry(&mut self, of: Object, all: Vec<Value>) -> JsResult<Object> {
        let l = self.list_of("FileList", all)?;
        if let Some(d) = self.cx.host_mut::<Obj>(of) {
            d.set_field("files", l.into());
        }
        Ok(l)
    }

    /// `DataTransfer` of a list of things.
    fn bearer(&mut self) -> JsResult<Object> {
        match self.field("of")?.as_object() {
            Some(o) => Ok(o),
            None => Err(self.cx.type_error("Illegal invocation")),
        }
    }

    /// `items`: first the texts and then the files. It is made each time.
    fn items(&mut self) -> JsResult<Object> {
        let me = self.me;
        let mut all = vec![];
        for (kind, text) in self.clip()?.borrow().iter() {
            let o = self.make("DataTransferItem", Data::Plain)?;
            let w = self.w.clone();
            let fields = vec![
                ("kind", "string".js(self.cx, &w)?),
                ("type", kind.as_str().js(self.cx, &w)?),
                ("text", text.as_str().js(self.cx, &w)?),
            ];
            if let Some(d) = self.cx.host_mut::<Obj>(o) {
                d.fields = fields;
            }
            all.push(o.into());
        }
        let files = self.carried(me)?;
        for f in self.listed(files)? {
            let o = self.make("DataTransferItem", Data::Plain)?;
            let kind = match net(self.cx, f) {
                Some(Net::Blob { kind, .. }) => kind.clone(),
                _ => String::new(),
            };
            let w = self.w.clone();
            let fields = vec![
                ("kind", "file".js(self.cx, &w)?),
                ("type", kind.js(self.cx, &w)?),
                ("file", f),
            ];
            if let Some(d) = self.cx.host_mut::<Obj>(o) {
                d.fields = fields;
            }
            all.push(o.into());
        }
        let l = self.list_of("DataTransferItemList", all)?;
        if let Some(d) = self.cx.host_mut::<Obj>(l) {
            d.set_field("of", me.into());
        }
        Ok(l)
    }

    fn add_item(&mut self) -> JsResult<()> {
        let of = self.bearer()?;
        let v = self.arg(0);
        if self.a.len() < 2 {
            if self.picked(v)?.is_none() {
                return Err(self.cx.type_error("parameter 1 is not of type 'File'"));
            }
            let old = self.carried(of)?;
            let mut all = self.listed(old)?;
            if all.len() < MAX {
                all.push(v);
            }
            self.carry(of, all)?;
            return Ok(());
        }
        let (text, kind) = (self.str(0)?, clip_kind(&self.str(1)?));
        let clip = match self.cx.host::<Obj>(of).map(|o| &o.data) {
            Some(Data::Clip(c)) => c.clone(),
            _ => return Ok(()),
        };
        let mut all = clip.borrow_mut();
        if all.iter().any(|d| d.0 == kind) {
            drop(all);
            return self.fail("NotSupportedError", "There is already an item of that type");
        }
        if all.len() < 32 {
            all.push((kind, text));
        }
        Ok(())
    }
}

macro_rules! listed {
    ($s:ident $c:ident) => {
        members!($s $c
            field "length";
            iter {
                let me = $c.me;
                let all = $c.listed(me)?;
                let a = $c.cx.new_array(all);
                let f = $c.cx.get_str(a, "values")?;
                $c.cx.call(f, a.into(), &[])?
            }
        );
    };
}

pub fn classes(t: &mut Table) {
    class!(t, "FileList", "", |c| {
        fun "item" 1 {
            let (me, i) = (c.me, c.index(0)?);
            c.listed(me)?.get(i).copied().unwrap_or(Value::NULL)
        }
    } + listed);
    class!(t, "DataTransferItem", "", |c| {
        field "kind", "type";
        fun "getAsFile" 0 { let f = c.field("file")?; if f.is_undefined() { Value::NULL } else { f } }
        fun "getAsString" 1 {
            let (f, t) = (c.arg(0), c.field("text")?);
            if !t.is_undefined() && c.cx.is_callable(f) { c.cx.call(f, Value::UNDEFINED, &[t])?; }
        }
        fun "webkitGetAsEntry" 0 { Value::NULL }
    });
    class!(t, "DataTransferItemList", "", |c| {
        fun "add" 1 { c.add_item()?; }
        fun "remove" 1 {
            let (of, i) = (c.bearer()?, c.index(0)?);
            let old = c.carried(of)?;
            let mut all = c.listed(old)?;
            if let Some(Data::Clip(d)) = c.cx.host::<Obj>(of).map(|o| &o.data) {
                let mut d = d.borrow_mut();
                if i < d.len() {
                    d.remove(i);
                } else if i - d.len() < all.len() {
                    all.remove(i - d.len());
                }
            }
            c.carry(of, all)?;
        }
        fun "clear" 0 {
            let of = c.bearer()?;
            if let Some(Data::Clip(d)) = c.cx.host::<Obj>(of).map(|o| &o.data) { d.borrow_mut().clear(); }
            c.carry(of, vec![])?;
        }
    } + listed);
    class!(t, "DataTransfer", "", |c| {
        new 0 { c.build("DataTransfer", Data::Clip(Clip::default()))? }
        fun "getData" 1 {
            let kind = clip_kind(&c.str(0)?);
            c.clip()?.borrow().iter().find(|d| d.0 == kind).map_or_else(String::new, |d| d.1.clone())
        }
        fun "setData" 2 {
            let (kind, text) = (clip_kind(&c.str(0)?), c.str(1)?);
            let all = c.clip()?;
            let mut all = all.borrow_mut();
            all.retain(|d| d.0 != kind);
            if all.len() < 32 { all.push((kind, text)); }
        }
        fun "clearData" 0 {
            let kind = c.opt_str(0)?.map(|k| clip_kind(&k));
            c.clip()?.borrow_mut().retain(|d| kind.as_ref().is_some_and(|k| *k != d.0));
        }
        get "types" {
            let me = c.me;
            let mut all = c.clip()?.borrow().iter().map(|d| d.0.clone()).collect::<Vec<_>>();
            let files = c.carried(me)?;
            if !c.listed(files)?.is_empty() { all.push("Files".into()); }
            all
        }
        get "files" { let me = c.me; c.carried(me)? }
        get "items" { c.items()? }
        rw "dropEffect" { let v = c.field("dropEffect")?; if v.is_undefined() { "none".js(c.cx, &c.w.clone())? } else { v } } { let v = c.arg(0); c.set_field("dropEffect", v)?; }
        rw "effectAllowed" { let v = c.field("effectAllowed")?; if v.is_undefined() { "uninitialized".js(c.cx, &c.w.clone())? } else { v } } { let v = c.arg(0); c.set_field("effectAllowed", v)?; }
        fun "setDragImage" 3 { }
    });
}
