use super::*;

pub(super) struct RowWindow {
    pub range: Range<usize>,
    count: usize,
    step: f64,
    scroll: f64,
    page: usize,
}

impl RowWindow {
    pub fn new(count: usize, step: f32, scroll: f32, height: f32, extra: usize) -> Self {
        let step = step.max(1.) as f64;
        let height = height.max(0.) as f64;
        let scroll = (scroll as f64).clamp(0., (count as f64 * step - height).max(0.));
        let first = (scroll / step).floor() as usize;
        let last = ((scroll + height) / step).ceil() as usize;
        let range = if height == 0. {
            0..0
        } else {
            first.saturating_sub(extra).min(count)..last.saturating_add(extra).min(count)
        };
        Self {
            range,
            count,
            step,
            scroll,
            page: (height / step).ceil() as usize,
        }
    }

    pub fn top(&self, index: usize) -> f32 {
        (index as f64 * self.step - self.scroll) as f32
    }

    pub fn ahead(&self, down: bool) -> Range<usize> {
        if down {
            self.range.end..self.range.end.saturating_add(self.page).min(self.count)
        } else {
            self.range.start.saturating_sub(self.page)..self.range.start
        }
    }
}

// A contiguous run of siblings. Never clone the tree or its labels to scroll.
// Only an expansion change rebuilds the index. Store paths, not pointers, so
// moving or cloning a state cannot leave a dangling reference.
#[derive(Clone, Debug)]
struct Span {
    start: usize,
    parent: Vec<usize>,
    siblings: Range<usize>,
}

#[derive(Default, Clone, Debug)]
pub(super) struct TreeIndex {
    spans: Vec<Span>,
    pub len: usize,
}

impl TreeIndex {
    pub fn build(tree: &VirtualTreeState) -> Self {
        let mut index = Self::default();
        index.visit(&tree.roots, &tree.expanded, &mut Vec::new());
        index
    }

    fn span(&mut self, parent: &[usize], siblings: Range<usize>) {
        if siblings.is_empty() {
            return;
        }
        self.spans.push(Span {
            start: self.len,
            parent: parent.to_vec(),
            siblings: siblings.clone(),
        });
        self.len += siblings.len();
    }

    fn visit(&mut self, nodes: &[TreeNode], open: &HashSet<String>, parent: &mut Vec<usize>) {
        let mut start = 0;
        if !open.is_empty() {
            for (i, node) in nodes.iter().enumerate() {
                if !node.children.is_empty() && open.contains(&node.id) {
                    self.span(parent, start..i + 1);
                    parent.push(i);
                    self.visit(&node.children, open, parent);
                    parent.pop();
                    start = i + 1;
                }
            }
        }
        self.span(parent, start..nodes.len());
    }

    pub fn rows(&self, tree: &VirtualTreeState, range: Range<usize>) -> Vec<FlatTreeRow> {
        let mut result = Vec::with_capacity(range.len());
        let first = self
            .spans
            .partition_point(|s| s.start + s.siblings.len() <= range.start);
        for span in &self.spans[first..] {
            if span.start >= range.end {
                break;
            }
            let mut nodes = tree.roots.as_slice();
            for &ancestor in &span.parent {
                nodes = &nodes[ancestor].children;
            }
            let from = span.siblings.start + range.start.saturating_sub(span.start);
            let to = span.siblings.start + (range.end - span.start).min(span.siblings.len());
            for node in &nodes[from..to] {
                let has_children = !node.children.is_empty();
                result.push(FlatTreeRow {
                    id: node.id.clone(),
                    label: node.label.clone(),
                    depth: span.parent.len(),
                    has_children,
                    expanded: has_children && tree.expanded.contains(&node.id),
                });
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jian_ui::TestAppContext;
    use std::cell::RefCell;

    struct List(Entity<VirtualListState>, Rc<RefCell<Vec<Range<usize>>>>);
    impl Render for List {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let queued = self.1.clone();
            VirtualList::new("million", self.0.clone(), 100., |_, _, _| {
                div().into_any_element()
            })
            .on_prefetch(move |r, _| queued.borrow_mut().push(r))
        }
    }

    #[test]
    fn million_rows_keep_partial_rows_and_prefetch_in_scroll_direction() {
        let mut cx = TestAppContext::new(320., 100.);
        let state = cx.app.new_entity(|_| VirtualListState::new(1_000_000, 20.));
        let queued = Rc::new(RefCell::new(vec![]));
        let view = cx.app.new_entity(|_| List(state.clone(), queued.clone()));
        let first = cx
            .render_view(&view)
            .unwrap()
            .bounds(("vlist-row", 0usize))
            .unwrap();
        cx.scroll(32., 50., 0., -10_000_006.);
        let snap = cx.render_view(&view).unwrap();
        let mid = snap.bounds(("vlist-row", 500_000usize)).unwrap();
        assert!((mid.origin.y - first.origin.y + 6.).abs() < 0.1);
        assert_eq!(mid.size.y, 20.);
        assert_eq!(state.read(&cx.app).visible_range(100.), 499_998..500_008);
        cx.scroll(32., 50., 0., 20.);
        assert_eq!(*queued.borrow(), vec![500_008..500_013, 499_992..499_997]);
        let end = RowWindow::new(1_000_000, 20., f32::MAX, 100., 0);
        assert_eq!(end.range, 999_995..1_000_000);
        assert!(end.ahead(true).is_empty());
        assert_eq!(RowWindow::new(3, 20., 6., 40., 0).range, 0..3);
    }

    #[test]
    fn nested_spans_survive_scrolling_then_invalidate_on_collapse() {
        let mut tree = VirtualTreeState::new(
            vec![
                TreeNode::branch(
                    "a",
                    "a",
                    vec![
                        TreeNode::branch("b", "b", vec![TreeNode::leaf("c", "c")]),
                        TreeNode::leaf("d", "d"),
                    ],
                ),
                TreeNode::leaf("e", "e"),
            ],
            20.,
        );
        tree.overscan = 0;
        tree.expand("a");
        tree.expand("b");
        tree.scroll_by(40., 40.);
        let (rows, total) = tree.visible_slice(40.);
        assert_eq!(total, 5);
        assert_eq!((rows[0].depth, rows[1].depth), (2, 1));
        assert_eq!(rows, tree.flattened_visible()[2..4]);
        tree.collapse("a");
        assert_eq!(tree.visible_slice(40.).0[1].id, "e");
    }
}
