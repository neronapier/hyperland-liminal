use crate::{
    events::{Event, Target},
    world::World,
};
use lb_js::Cx;
use std::rc::Rc;

pub fn fire(_w: &Rc<World>, _cx: &mut Cx, _target: Target, _event: &Event) -> bool {
    true
}
