use crate::{
    flow::{Flow, MinMax, Out, Space},
    task::Calls,
    tree::BoxId,
};

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space) -> Out {
    c.call(crate::block::layout_root(e, c.clone(), id, space))
        .await
}
pub async fn sizes<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId) -> MinMax {
    let mut out = MinMax::default();
    for k in &e.get(id).children {
        out = out.union(c.call(crate::sizes::outer(e, c.clone(), *k, 0.0)).await);
    }
    out
}
