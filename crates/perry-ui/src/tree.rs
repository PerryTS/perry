//! The nodes of the tree view, and the state of a tree that a backend draws as a flat list.

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard, PoisonError};

struct Node {
    id: String,
    label: String,
    children: Vec<i64>,
}

/// Not thread-local: on Android the program and the taps run on different threads.
static NODES: Mutex<Vec<Node>> = Mutex::new(Vec::new());

fn nodes() -> MutexGuard<'static, Vec<Node>> {
    NODES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn index(node: i64) -> Option<usize> {
    usize::try_from(node.checked_sub(1)?).ok()
}

fn read<T>(node: i64, read: impl FnOnce(&Node) -> T) -> Option<T> {
    nodes().get(index(node)?).map(read)
}

/// A node without children. Nodes count from 1.
pub fn create(id: String, label: String) -> i64 {
    let mut nodes = nodes();
    nodes.push(Node {
        id,
        label,
        children: Vec::new(),
    });
    nodes.len() as i64
}

/// Add `child` after the other children of `parent`, unless the tree would contain itself.
pub fn add_child(parent: i64, child: i64) {
    if descendants(child).contains(&parent) {
        return;
    }
    let mut nodes = nodes();
    if let Some(parent) = index(parent).and_then(|i| nodes.get_mut(i)) {
        parent.children.push(child);
    }
}

pub fn id(node: i64) -> Option<String> {
    read(node, |node| node.id.clone())
}

pub fn label(node: i64) -> Option<String> {
    read(node, |node| node.label.clone())
}

pub fn children(node: i64) -> Vec<i64> {
    read(node, |node| node.children.clone()).unwrap_or_default()
}

pub fn child_count(node: i64) -> usize {
    read(node, |node| node.children.len()).unwrap_or(0)
}

pub fn child_at(node: i64, at: usize) -> Option<i64> {
    read(node, |node| node.children.get(at).copied())?
}

/// `node` and every node below it, each once: a parent can hold the same child twice.
fn descendants(node: i64) -> HashSet<i64> {
    let mut seen = HashSet::new();
    let mut below = vec![node];
    while let Some(node) = below.pop() {
        if seen.insert(node) {
            below.extend(children(node));
        }
    }
    seen
}

pub fn is_branch(node: i64) -> bool {
    read(node, |node| !node.children.is_empty()).unwrap_or(false)
}

/// A visible node.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row {
    pub node: i64,
    pub depth: usize,
}

/// Which nodes of a tree are open. The root starts open.
pub struct Outline {
    root: i64,
    open: HashSet<i64>,
}

impl Outline {
    pub fn new(root: i64) -> Self {
        Self {
            root,
            open: HashSet::from([root]),
        }
    }

    pub fn is_open(&self, node: i64) -> bool {
        self.open.contains(&node)
    }

    pub fn toggle(&mut self, node: i64) {
        if !self.open.remove(&node) {
            self.open.insert(node);
        }
    }

    pub fn expand_all(&mut self) {
        self.open = descendants(self.root);
    }

    /// Close every node but the root.
    pub fn collapse_all(&mut self) {
        self.open = HashSet::from([self.root]);
    }

    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut next = vec![Row {
            node: self.root,
            depth: 0,
        }];
        while let Some(row) = next.pop() {
            if read(row.node, |_| ()).is_none() {
                continue;
            }
            if self.is_open(row.node) {
                let depth = row.depth + 1;
                let below = children(row.node).into_iter().rev();
                next.extend(below.map(|node| Row { node, depth }));
            }
            rows.push(row);
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str) -> i64 {
        create(name.into(), name.to_uppercase())
    }

    fn drawn(outline: &Outline) -> Vec<(String, usize)> {
        let rows = outline.rows().into_iter();
        rows.map(|row| (id(row.node).unwrap(), row.depth)).collect()
    }

    #[test]
    fn rows_are_the_open_nodes_in_order() {
        let (root, a, b, c) = (node("root"), node("a"), node("b"), node("c"));
        add_child(a, c);
        add_child(root, a);
        add_child(root, b);
        let mut outline = Outline::new(root);
        let row = |id: &str, depth| (id.to_string(), depth);
        let closed = [row("root", 0), row("a", 1), row("b", 1)];
        assert_eq!(drawn(&outline), closed);

        outline.toggle(a);
        outline.collapse_all();
        assert_eq!(drawn(&outline), closed);
        outline.expand_all();
        let open = [row("root", 0), row("a", 1), row("c", 2), row("b", 1)];
        assert_eq!(drawn(&outline), open);
        assert!(is_branch(a) && !is_branch(c));

        outline.toggle(root);
        outline.expand_all();
        assert_eq!(drawn(&outline), open);
    }

    #[test]
    fn expand_all_opens_what_is_below_an_open_node() {
        let (root, a, b, leaf) = (node("root"), node("a"), node("b"), node("leaf"));
        add_child(b, leaf);
        add_child(a, b);
        add_child(root, a);
        let mut outline = Outline::new(root);
        outline.toggle(a);
        outline.expand_all();
        assert_eq!(drawn(&outline).last(), Some(&("leaf".to_string(), 3)));
    }

    #[test]
    fn repeated_children_are_kept_and_searched_once() {
        let chain: Vec<i64> = (0..40).map(|_| node("n")).collect();
        for pair in chain.windows(2).rev() {
            add_child(pair[0], pair[1]);
            add_child(pair[0], pair[1]);
        }
        assert_eq!(child_count(chain[0]), 2);
        assert_eq!(child_at(chain[0], 1), Some(chain[1]));
        assert_eq!(child_at(chain[0], 2), None);
    }

    #[test]
    fn a_node_cannot_contain_itself() {
        let (a, b) = (node("a"), node("b"));
        add_child(a, b);
        add_child(b, a);
        add_child(a, a);
        assert_eq!((children(a), children(b)), (vec![b], vec![]));
    }

    #[test]
    fn a_handle_that_names_no_node_is_ignored() {
        for handle in [0, -1, i64::MIN, i64::MAX] {
            add_child(handle, handle);
            assert_eq!((id(handle), label(handle)), (None, None));
            assert!(Outline::new(handle).rows().is_empty());
        }
    }
}
