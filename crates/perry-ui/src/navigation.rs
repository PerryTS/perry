//! The pages of each `NavStack`, of which the last one shows. The first page is a layer that
//! holds the children the program adds to the stack itself, such as the bodies of its routes:
//! a push hides them together, and the route that is hidden stays hidden after a pop.

use std::cell::RefCell;
use std::collections::HashMap;

/// How a backend changes its widgets.
#[derive(Clone, Copy)]
pub struct Ops {
    pub add_child: fn(i64, i64),
    pub remove_child: fn(i64, i64),
    pub set_hidden: fn(i64, bool),
}

struct Stack {
    pages: Vec<i64>,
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
        ops,
    };
    STACKS.with_borrow_mut(|stacks| stacks.insert(stack, pages));
    stack
}

/// The widget that holds the children of `widget`.
pub fn host(widget: i64) -> i64 {
    STACKS.with_borrow(|stacks| stacks.get(&widget).map_or(widget, |stack| stack.pages[0]))
}

/// Show `page` over the pages of `stack`. It leaves the place it has in a stack.
pub fn push(stack: i64, page: i64) {
    let Some((top, ops)) = top(stack).filter(|(top, _)| *top != page) else {
        return;
    };
    let owner = STACKS.with_borrow(|stacks| {
        let mut owners = stacks
            .iter()
            .filter(|(_, owner)| owner.pages.contains(&page));
        owners.next().map(|(owner, _)| *owner)
    });
    if let Some(owner) = owner {
        remove(owner, page);
    }
    STACKS.with_borrow_mut(|stacks| {
        if let Some(stack) = stacks.get_mut(&stack) {
            stack.pages.push(page);
        }
    });
    (ops.set_hidden)(top, true);
    (ops.add_child)(stack, page);
    (ops.set_hidden)(page, false);
}

/// Go back to the page under the last one, if there is one.
pub fn pop(stack: i64) {
    if let Some((page, _)) = top(stack) {
        remove(stack, page);
    }
}

/// Take out `page`, and show the one under it if it was the last one. Returns whether it was a
/// page over the first one of `stack`.
pub fn remove(stack: i64, page: i64) -> bool {
    let removed = STACKS.with_borrow_mut(|stacks| {
        let stack = stacks.get_mut(&stack)?;
        let at = stack
            .pages
            .iter()
            .skip(1)
            .position(|other| *other == page)?
            + 1;
        stack.pages.remove(at);
        let below = (at == stack.pages.len()).then(|| stack.pages[at - 1]);
        Some((below, stack.ops))
    });
    let Some((below, ops)) = removed else {
        return false;
    };
    (ops.remove_child)(stack, page);
    if let Some(below) = below {
        (ops.set_hidden)(below, false);
    }
    true
}

/// Take out the pages over the first one, if `widget` is a stack. Returns its [`host`].
pub fn clear(widget: i64) -> i64 {
    let first = host(widget);
    while let Some((page, _)) = top(widget).filter(|(page, _)| *page != first) {
        remove(widget, page);
    }
    first
}

fn top(stack: i64) -> Option<(i64, Ops)> {
    STACKS.with_borrow(|stacks| {
        let stack = stacks.get(&stack)?;
        Some((*stack.pages.last()?, stack.ops))
    })
}

pub(crate) fn release(stack: i64) {
    STACKS.with_borrow_mut(|stacks| stacks.remove(&stack));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    thread_local! {
        static PARENTS: RefCell<HashMap<i64, i64>> = RefCell::default();
        static HIDDEN: RefCell<HashSet<i64>> = RefCell::default();
    }

    const OPS: Ops = Ops {
        add_child: |parent, child| {
            let old = PARENTS.with_borrow_mut(|all| all.insert(child, parent));
            assert_eq!(old, None, "{child} already has a parent");
        },
        remove_child: |parent, child| {
            let old = PARENTS.with_borrow_mut(|all| all.remove(&child));
            assert_eq!(old, Some(parent), "{child} is not in {parent}");
        },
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

    fn shown(stack: i64) -> Vec<i64> {
        let mut shown = PARENTS.with_borrow(|parents| {
            let pages = parents.iter().filter(|(_, parent)| **parent == stack);
            pages.map(|(page, _)| *page).collect::<Vec<_>>()
        });
        shown.retain(|page| HIDDEN.with_borrow(|hidden| !hidden.contains(page)));
        shown
    }

    #[test]
    fn only_the_last_page_shows() {
        assert_eq!(create(1, 2, OPS), 1);
        assert_eq!((host(1), host(3)), (2, 3));
        pop(1);
        assert_eq!(shown(1), [2]);
        push(1, 3);
        push(1, 4);
        push(1, 4);
        assert_eq!(shown(1), [4]);
        push(1, 3);
        assert_eq!(shown(1), [3]);
        pop(1);
        assert_eq!(shown(1), [4]);
        pop(1);
        assert_eq!(shown(1), [2]);
        push(1, 3);
        assert_eq!(shown(1), [3], "a popped page comes back");
        crate::widget::release(1);
        assert_eq!(host(1), 1);
    }

    #[test]
    fn a_page_can_leave_from_any_place() {
        create(1, 2, OPS);
        create(5, 6, OPS);
        for page in [3, 4, 7] {
            push(1, page);
        }
        push(5, 7);
        assert_eq!((shown(1), shown(5)), (vec![4], vec![7]));
        assert!(remove(1, 3) && !remove(1, 3) && !remove(1, 2));
        assert_eq!(shown(1), [4]);
        pop(1);
        assert_eq!((shown(1), shown(5)), (vec![2], vec![7]));
        push(1, 3);
        push(1, 4);
        assert_eq!((clear(1), clear(9)), (2, 9));
        assert_eq!(shown(1), [2]);
        assert!(PARENTS.with_borrow(|all| !all.contains_key(&3) && !all.contains_key(&4)));
    }
}
