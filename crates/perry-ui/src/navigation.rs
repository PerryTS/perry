//! The pages of each `NavStack`, of which the last one shows. The first page is a layer that
//! holds the children the program adds to the stack itself, such as the bodies of its routes:
//! a push hides them together, and the route that is hidden stays hidden after a pop.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

/// How a backend changes its widgets.
#[derive(Clone, Copy)]
pub struct Ops {
    pub add_child: fn(i64, i64),
    pub set_hidden: fn(i64, bool),
}

struct Stack {
    pages: Vec<i64>,
    /// Every page it ever had: a popped one stays inside, hidden.
    inside: HashSet<i64>,
    ops: Ops,
}

thread_local! {
    static STACKS: RefCell<HashMap<i64, Stack>> = RefCell::default();
}

/// Make the layers `stack` and `first` a navigation stack. Returns `stack`.
pub fn create(stack: i64, first: i64, ops: Ops) -> i64 {
    (ops.add_child)(stack, first);
    let pages = Stack {
        pages: vec![first],
        inside: HashSet::new(),
        ops,
    };
    STACKS.with_borrow_mut(|stacks| stacks.insert(stack, pages));
    stack
}

/// The widget that holds the children of `widget`.
pub fn host(widget: i64) -> i64 {
    STACKS.with_borrow(|stacks| stacks.get(&widget).map_or(widget, |stack| stack.pages[0]))
}

/// Show `page` over the pages of `stack`.
pub fn push(stack: i64, page: i64) {
    let pushed = STACKS.with_borrow_mut(|stacks| {
        let stack = stacks.get_mut(&stack)?;
        let top = *stack.pages.last()?;
        // A page is in the stack once.
        stack.pages.retain(|other| *other != page);
        stack.pages.push(page);
        (top != page).then(|| (top, stack.inside.insert(page), stack.ops))
    });
    if let Some((top, new, ops)) = pushed {
        (ops.set_hidden)(top, true);
        if new {
            (ops.add_child)(stack, page);
        }
        (ops.set_hidden)(page, false);
    }
}

/// Go back to the page under the last one, if there is one.
pub fn pop(stack: i64) {
    let popped = STACKS.with_borrow_mut(|stacks| {
        let stack = stacks.get_mut(&stack)?;
        let below = *stack.pages.iter().nth_back(1)?;
        Some((stack.pages.pop()?, below, stack.ops))
    });
    if let Some((page, below, ops)) = popped {
        (ops.set_hidden)(page, true);
        (ops.set_hidden)(below, false);
    }
}

pub(crate) fn release(stack: i64) {
    STACKS.with_borrow_mut(|stacks| stacks.remove(&stack));
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static CHILDREN: RefCell<Vec<(i64, i64)>> = const { RefCell::new(Vec::new()) };
        static HIDDEN: RefCell<HashSet<i64>> = RefCell::default();
    }

    const OPS: Ops = Ops {
        add_child: |parent, child| CHILDREN.with_borrow_mut(|all| all.push((parent, child))),
        set_hidden: |widget, hidden| {
            HIDDEN.with_borrow_mut(|all| {
                if hidden {
                    all.insert(widget);
                } else {
                    all.remove(&widget);
                }
            })
        },
    };

    fn visible(pages: &[i64]) -> Vec<i64> {
        HIDDEN.with_borrow(|hidden| {
            let shown = pages.iter().filter(|page| !hidden.contains(page));
            shown.copied().collect()
        })
    }

    #[test]
    fn only_the_last_page_shows() {
        let pages = [2, 3, 4];
        assert_eq!(create(1, 2, OPS), 1);
        assert_eq!((host(1), host(3)), (2, 3));
        pop(1);
        assert_eq!(visible(&pages[..1]), [2]);
        push(1, 3);
        push(1, 4);
        assert_eq!(visible(&pages), [4]);
        push(1, 3);
        assert_eq!(visible(&pages), [3]);
        pop(1);
        assert_eq!(visible(&pages), [4]);
        pop(1);
        assert_eq!(visible(&pages), [2]);
        push(1, 3);
        push(1, 3);
        assert_eq!(visible(&pages), [3]);
        pop(1);
        assert_eq!(visible(&pages), [2]);
        let added = CHILDREN.with_borrow(Clone::clone);
        assert_eq!(added, [(1, 2), (1, 3), (1, 4)], "a page is added once");
        crate::widget::release(1);
        assert_eq!(host(1), 1);
    }
}
