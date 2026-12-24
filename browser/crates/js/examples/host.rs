//! All that a host needs, in small: `cargo run -p lb-js --example host`.
//! A toy document whose nodes are objects of scripts, with an exotic list, promises, modules and limits.
use lb_js::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

/// The document belongs to the host. The engine only sees numbers of nodes.
#[derive(Default)]
struct Tree {
    tags: Vec<String>,
    children: Vec<Vec<usize>>,
    /// The only wrapper of each node.
    wrappers: HashMap<usize, Weak>,
}
type Shared = Rc<RefCell<Tree>>;

struct NodeData {
    tree: Shared,
    id: usize,
}
impl HostData for NodeData {
    /// The document (node 0) keeps alive the wrappers of what hangs from it, with what scripts have added.
    fn trace(&self, t: &mut Tracer) {
        if self.id == 0 {
            let tree = self.tree.borrow();
            let mut todo = vec![0];
            while let Some(n) = todo.pop() {
                if let Some(w) = tree.wrappers.get(&n).and_then(Weak::get) {
                    t.object(w);
                }
                todo.extend(&tree.children[n]);
            }
        }
    }
}
struct ListData {
    tree: Shared,
    of: usize,
}
impl HostData for ListData {}

/// `list[0]`, `list.length` comes from the prototype.
struct ListAccess;
impl Exotic for ListAccess {
    fn get_own(&self, cx: &mut Cx, obj: Object, key: PropKey) -> JsResult<Option<PropDesc>> {
        let PropKey::Index(i) = key else {
            return Ok(None);
        };
        let Some(l) = cx.host::<ListData>(obj) else {
            return Ok(None);
        };
        let (tree, node) = (
            l.tree.clone(),
            l.tree.borrow().children[l.of].get(i as usize).copied(),
        );
        Ok(node.map(|n| PropDesc::data(wrap(cx, &tree, n).into(), false, true, true)))
    }
    fn own_keys(&self, cx: &mut Cx, obj: Object) -> JsResult<Vec<PropKey>> {
        let n = cx
            .host::<ListData>(obj)
            .map_or(0, |l| l.tree.borrow().children[l.of].len());
        Ok((0..n as u32).map(PropKey::Index).collect())
    }
    fn set(
        &self,
        _: &mut Cx,
        _: Object,
        key: PropKey,
        _: Value,
        _: Value,
    ) -> JsResult<Option<bool>> {
        Ok(matches!(key, PropKey::Index(_)).then_some(false))
    }
}

#[derive(Clone, Copy)]
struct Classes {
    node: ClassId,
    element: ClassId,
    list: ClassId,
}
thread_local!(static CLASSES: RefCell<Option<Classes>> = const { RefCell::new(None) });
fn classes() -> Classes {
    CLASSES.with(|c| c.borrow().expect("defined at the start"))
}

fn wrap(cx: &mut Cx, tree: &Shared, id: usize) -> Object {
    if let Some(o) = tree.borrow().wrappers.get(&id).and_then(Weak::get) {
        return o;
    }
    let class = if id == 0 {
        classes().node
    } else {
        classes().element
    };
    let o = cx.new_host(
        class,
        NodeData {
            tree: tree.clone(),
            id,
        },
    );
    let w = cx.weak_handle(o);
    tree.borrow_mut().wrappers.insert(id, w);
    o
}
fn node(cx: &mut Cx, v: Value) -> JsResult<(Shared, usize)> {
    match cx.host::<NodeData>(v) {
        Some(n) => Ok((n.tree.clone(), n.id)),
        None => Err(cx.type_error("Illegal invocation")),
    }
}

fn define_classes(cx: &mut Cx) {
    let node_class = cx.define_class(
        ClassSpec::new("Node")
            .method("appendChild", 1, |cx, args| {
                let (tree, me) = node(cx, args.this)?;
                let (_, child) = node(cx, args.get(0))?;
                tree.borrow_mut().children[me].push(child);
                Ok(args.get(0))
            })
            .getter("childNodes", |cx, args| {
                let (tree, of) = node(cx, args.this)?;
                Ok(cx.new_host(classes().list, ListData { tree, of }).into())
            })
            .constant("ELEMENT_NODE", 1.0),
    );
    let element = cx.define_class(
        ClassSpec::new("Element")
            .inherits(node_class)
            // Scripts may write `new Element("p")` and `class X extends Element`.
            .constructor(1, |cx, args| {
                let tag = cx.to_rust_string(args.get(0))?;
                let doc = cx.global();
                let doc = cx.get_str(doc, "document")?;
                let (tree, _) = node(cx, doc)?;
                let id = {
                    let mut t = tree.borrow_mut();
                    t.tags.push(tag);
                    t.children.push(vec![]);
                    t.tags.len() - 1
                };
                let o = cx.construct_host(
                    args,
                    classes().element,
                    NodeData {
                        tree: tree.clone(),
                        id,
                    },
                )?;
                let w = cx.weak_handle(o);
                tree.borrow_mut().wrappers.insert(id, w);
                Ok(o.into())
            })
            .accessor(
                "tagName",
                |cx, args| {
                    let (tree, id) = node(cx, args.this)?;
                    Ok(cx.string(&tree.borrow().tags[id].to_uppercase()).into())
                },
                |cx, args| {
                    let (tree, id) = node(cx, args.this)?;
                    tree.borrow_mut().tags[id] = cx.to_rust_string(args.get(0))?;
                    Ok(Value::UNDEFINED)
                },
            ),
    );
    let list = cx.define_class(
        ClassSpec::new("NodeList")
            .getter("length", |cx, args| match cx.host::<ListData>(args.this) {
                Some(l) => Ok(l.tree.borrow().children[l.of].len().into()),
                None => Err(cx.type_error("Illegal invocation")),
            })
            .exotic(ListAccess),
    );
    CLASSES.with(|c| {
        *c.borrow_mut() = Some(Classes {
            node: node_class,
            element,
            list,
        })
    });
}

/// Imports that wait for the loader: in a browser, for the network.
#[derive(Default, Clone)]
struct Host {
    imports: Rc<RefCell<Vec<DynamicImport>>>,
}
impl Hooks for Host {
    fn import_dynamic(&self, _: &mut Cx, import: DynamicImport) {
        self.imports.borrow_mut().push(import);
    }
    fn import_meta(&self, cx: &mut Cx, module: ModuleId, meta: Object) {
        let url = cx.module_name(module);
        let url = cx.string(&url);
        cx.define_value(meta, "url", url);
    }
    fn rejection(&self, cx: &mut Cx, _: Object, reason: Value, handled: bool) {
        println!(
            "promise rejected (handled: {handled}): {}",
            cx.exception_info(reason)
        );
    }
    fn report(&self, cx: &mut Cx, error: Value) {
        println!("uncaught: {}", cx.exception_info(error));
    }
}

const FILES: &[(&str, &str)] = &[
    (
        "main.js",
        "import {twice} from './lib.js'; import cfg from './cfg.json' with {type: 'json'};\nprint('module', twice(cfg.n), import.meta.url);",
    ),
    ("./lib.js", "export const twice = x => x * 2;"),
    ("./cfg.json", "{\"n\": 21}"),
];

/// Loads a module and all it needs, once each. A browser would do this as the files arrive.
fn load(cx: &mut Cx, name: &str, done: &mut HashMap<String, ModuleId>) -> JsResult<ModuleId> {
    if let Some(m) = done.get(name) {
        return Ok(*m);
    }
    let Some((_, text)) = FILES.iter().find(|f| f.0 == name) else {
        return Err(cx.type_error(format!("Cannot find module '{name}'")));
    };
    let m = if name.ends_with(".json") {
        let v = cx.parse_json(text)?;
        cx.new_value_module(name, &[("default", v)])
    } else {
        cx.compile_module(text, name)?
    };
    done.insert(name.into(), m);
    for (i, r) in cx.module_requests(m).into_iter().enumerate() {
        let target = load(cx, &r.specifier, done)?;
        cx.link_module(m, i, target);
    }
    Ok(m)
}

fn main() {
    let mut engine = Engine::new(Config {
        memory_limit: 256 << 20,
        ..Default::default()
    });
    let host = Host::default();
    engine.set_hooks(host.clone());
    let page = engine.new_realm();
    let frame = engine.new_realm();

    let kept = engine.enter(page, |cx| {
        define_classes(cx);
        for c in [classes().node, classes().element, classes().list] {
            cx.install_class(c);
        }
        let global = cx.global();
        cx.define_function(global, "print", 1, |cx, args| {
            let parts: JsResult<Vec<String>> =
                args.slice().iter().map(|v| cx.to_rust_string(*v)).collect();
            println!("{}", parts?.join(" "));
            Ok(Value::UNDEFINED)
        });
        let tree = Shared::default();
        tree.borrow_mut().tags.push("#document".into());
        tree.borrow_mut().children.push(vec![]);
        let document = wrap(cx, &tree, 0);
        cx.define_value(global, "document", document);

        // A promise that Rust settles later, and one of a script that Rust listens to.
        let ready = cx.new_promise();
        cx.define_value(global, "ready", ready);
        cx.global_handle(ready)
    });

    let script = "
        class Card extends Element { constructor() { super('div'); this.extra = {n: 7}; } }
        const c = new Card();
        document.appendChild(c); document.appendChild(new Element('p'));
        print(document.childNodes.length, document.childNodes[0].tagName, c instanceof Node);
        ready.then(v => print('ready with', v));
        import('main.js').then(() => print('imported'));
        function fail() { null.x; }
    ";
    engine.enter(page, |cx| {
        if let Err(Error::Throw(e)) = cx.eval_script(script, "page.html", 12) {
            println!("{}", cx.exception_info(e));
        }
        if let Some(p) = kept.get().as_object() {
            let v = cx.string("Gonzales Alberto");
            cx.resolve_promise(p, v.into());
        }
        cx.queue_microtask(|cx| {
            let g = cx.global();
            let f = cx.get_str(g, "fail")?;
            cx.call(f, Value::UNDEFINED, &[]).map(|_| ())
        });
        let _ = cx.run_jobs();
        for import in host.imports.take() {
            let m = load(cx, &import.request.specifier, &mut HashMap::new());
            cx.finish_import(&import, m);
        }
        let _ = cx.run_jobs();
    });

    // `extra` survives: the document marks the wrappers of its nodes.
    engine.collect_garbage();
    engine.enter(page, |cx| {
        let _ = cx.eval("print('after collecting:', document.childNodes[0].extra.n)");
    });

    // A realm has its own objects, and a script that does not end is stopped.
    engine.set_time_limit(Some(Duration::from_millis(50)));
    engine.enter(frame, |cx| println!("{:?}", cx.eval("for (;;) {}").err()));
    engine.set_time_limit(None);
    println!("{:?}", engine.memory_usage());
}
