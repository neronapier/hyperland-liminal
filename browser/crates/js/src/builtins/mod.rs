//! The standard library.
pub mod date;
pub mod promise;
pub mod typed;

use crate::api::ClassId;
use crate::atoms::atom;
use crate::cx::*;
use crate::heap::*;
use crate::kinds::*;
use crate::value::*;

impl Cx {
    pub(crate) fn new_realm(&mut self) -> RealmId {
        let id = RealmId(self.realms.len() as u32);
        let before = std::mem::replace(&mut self.realm, id);
        let root = self.heap.root_shape(None);
        let object = self.alloc_obj(root, Kind::Ordinary, 0);
        let shape = self.heap.root_shape(Some(object));
        let global = self.alloc_obj(shape, Kind::Ordinary, 0);
        self.realms.push(Realm {
            global,
            global_this: global,
            intr: vec![object; INTRINSICS],
            lex: FxMap::default(),
            lex_vals: vec![],
            classes: vec![],
            shapes: [shape; 5],
            alive: true,
            last_match: None,
            math_seed: 0x9E37_79B9_7F4A_7C15 ^ id.0 as u64,
        });
        self.init_realm();
        self.realm = before;
        id
    }
    fn init_realm(&mut self) {
        use Intr::*;
        let object = self.intr(ObjectProto);
        for i in FunctionProto as usize + 1..Intr::Object as usize {
            self.r_mut().intr[i] = self.new_object_with_proto(Some(object));
        }
        let s = self.heap.root_shape(Some(object));
        let s = self.heap.extend_shape(s, PropKey::Str(atom::value), WEC);
        self.r_mut().shapes[4] = self.heap.extend_shape(s, PropKey::Str(atom::done), WEC);
        fn nothing(_: &mut Cx, _: &Args) -> JsResult {
            Ok(Value::UNDEFINED)
        }
        let n = Native {
            f: nothing,
            rust: None,
            captures: vec![],
            realm: self.realm,
        };
        let f = self.native_raw(atom::empty.into(), 0, n, object, 0);
        self.r_mut().intr[FunctionProto as usize] = f;
        let array = self.intr(ArrayProto);
        self.r_mut().shapes[1] = self.heap.root_shape(Some(array));
        self.init_promise();
        let g = self.global();
        self.put_raw(g, PropKey::Str(atom::global_this), g.into(), WC);
        let _ = ClassId(0);
    }
    pub(crate) fn r_mut(&mut self) -> &mut Realm {
        &mut self.realms[self.realm.0 as usize]
    }
}
impl Cx {
    pub fn parse_json(&mut self, _text: &str) -> JsResult { Ok(Value::NULL) }
    pub fn stringify_json(&mut self, _v: Value) -> JsResult<Option<String>> { Ok(None) }
}
