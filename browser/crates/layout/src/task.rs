//! Recursion that does not use the stack of the program. Layout is recursive by nature, and a page can nest as deep as
//! it wants: each call is a future kept in a list, and only the last one runs.
use std::{
    cell::{Cell, RefCell},
    future::Future,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

type Task<'a> = Pin<Box<dyn Future<Output = ()> + 'a>>;

pub struct Calls<'a>(Rc<RefCell<Vec<Task<'a>>>>);

impl Clone for Calls<'_> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<'a> Calls<'a> {
    /// To be awaited at once: the caller stops until it ends.
    pub fn call<T: 'a>(&self, f: impl Future<Output = T> + 'a) -> Call<T> {
        let slot = Rc::new(Cell::new(None));
        let result = slot.clone();
        self.0
            .borrow_mut()
            .push(Box::pin(async move { slot.set(Some(f.await)) }));
        Call(result)
    }
}

pub struct Call<T>(Rc<Cell<Option<T>>>);

impl<T> Future for Call<T> {
    type Output = T;
    fn poll(self: Pin<&mut Self>, _: &mut Context) -> Poll<T> {
        self.0.take().map_or(Poll::Pending, Poll::Ready)
    }
}

/// Runs `start` and all that it calls. `None` only if a call was made and not awaited.
pub fn run<'a, T: 'a, F: Future<Output = T> + 'a>(start: impl FnOnce(Calls<'a>) -> F) -> Option<T> {
    let new = Calls(Rc::default());
    let result = new.call(start(new.clone()));
    let mut stack: Vec<Task<'a>> = std::mem::take(&mut *new.0.borrow_mut());
    let mut context = Context::from_waker(Waker::noop());
    while let Some(top) = stack.last_mut() {
        if top.as_mut().poll(&mut context).is_ready() {
            stack.pop();
        }
        let before = stack.len();
        stack.append(&mut new.0.borrow_mut());
        debug_assert!(stack.len() <= before + 1);
    }
    result.0.take()
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn depth(c: Calls<'_>, n: u32) -> u32 {
        if n == 0 {
            return 0;
        }
        let below = c.call(depth(c.clone(), n - 1)).await;
        below + 1
    }

    #[test]
    fn as_deep_as_needed() {
        assert_eq!(run(|c| depth(c, 300_000)), Some(300_000));
    }

    #[test]
    fn several_calls_in_order() {
        async fn fib(c: Calls<'_>, n: u32) -> u32 {
            if n < 2 {
                return n;
            }
            let a = c.call(fib(c.clone(), n - 1)).await;
            a + c.call(fib(c.clone(), n - 2)).await
        }
        assert_eq!(run(|c| fib(c, 15)), Some(610));
    }
}
