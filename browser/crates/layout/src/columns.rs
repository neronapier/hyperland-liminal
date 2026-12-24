use crate::{
    flow::{Flow, Out, Space},
    task::Calls,
    tree::BoxId,
};

pub async fn layout<'a>(e: &'a Flow<'a>, c: Calls<'a>, id: BoxId, space: Space, width: f32) -> Out {
    c.call(crate::block::layout(
        e,
        c.clone(),
        crate::block::Block {
            id,
            space,
            width,
            floats: Default::default(),
            at: Default::default(),
            root: true,
        },
    ))
    .await
}
pub fn gap(e: &Flow, id: BoxId, base: f32) -> f32 {
    let s = e.style(id);
    s.flex
        .column_gap
        .as_ref()
        .map_or(s.font.size, |g| g.resolve(base))
}
