//! Floating tabs remember their group and the split lost when its last tab leaves.
use super::*;
use std::collections::HashMap;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct TabOrigin {
    group: NodeId,
    previous: Option<Panel>,
    next: Option<Panel>,
    index: usize,
}

// Only the lost divider is saved. Children name live nodes, floating groups
// or other collapsed dividers, so returning never rolls back a layout edit.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct SplitOrigin {
    id: NodeId,
    first: NodeId,
    second: NodeId,
    vertical: bool,
    ratio: f32,
}

impl SplitOrigin {
    fn contains(&self, id: NodeId) -> bool {
        self.first == id || self.second == id
    }
}

impl Detached {
    pub(super) fn valid_origin(&self, library: &Library, root: Option<&Node>) -> bool {
        let neighbor = |p| p != self.panel && library.contains(p);
        match self.origin {
            Some(origin) => {
                origin.previous.is_none_or(neighbor)
                    && origin.next.is_none_or(neighbor)
                    && (origin.previous.is_none() || origin.previous != origin.next)
                    && !matches!(
                        root.and_then(|n| n.by_id(origin.group)),
                        Some(Node::Split { .. })
                    )
            }
            None => true,
        }
    }

    pub(super) fn forget_neighbor(&mut self, panel: Panel) {
        if let Some(origin) = &mut self.origin {
            if origin.previous == Some(panel) {
                origin.previous = None;
            }
            if origin.next == Some(panel) {
                origin.next = None;
            }
        }
    }
}

impl Node {
    pub(super) fn id(&self) -> Option<NodeId> {
        match self {
            Self::Group { id, .. } | Self::Split { id, .. } => *id,
        }
    }

    fn ensure_id(&mut self, allocate: &mut impl FnMut() -> NodeId) -> NodeId {
        match self {
            Self::Group { id, .. } | Self::Split { id, .. } => *id.get_or_insert_with(allocate),
        }
    }

    fn collect_ids(&self, ids: &mut HashSet<NodeId>) {
        ids.extend(self.id());
        if let Self::Split { first, second, .. } = self {
            first.collect_ids(ids);
            second.collect_ids(ids);
        }
    }

    fn by_id(&self, id: NodeId) -> Option<&Self> {
        if self.id() == Some(id) {
            return Some(self);
        }
        let Self::Split { first, second, .. } = self else {
            return None;
        };
        first.by_id(id).or_else(|| second.by_id(id))
    }

    fn by_id_mut(&mut self, id: NodeId) -> Option<&mut Self> {
        if self.id() == Some(id) {
            return Some(self);
        }
        let Self::Split { first, second, .. } = self else {
            return None;
        };
        first.by_id_mut(id).or_else(|| second.by_id_mut(id))
    }

    fn split_origin(
        &mut self,
        group: NodeId,
        allocate: &mut impl FnMut() -> NodeId,
    ) -> Option<SplitOrigin> {
        let Self::Split {
            id,
            vertical,
            ratio,
            first,
            second,
        } = self
        else {
            return None;
        };
        if first.id() != Some(group) && second.id() != Some(group) {
            return first
                .split_origin(group, allocate)
                .or_else(|| second.split_origin(group, allocate));
        }
        Some(SplitOrigin {
            first: first.ensure_id(allocate),
            second: second.ensure_id(allocate),
            id: *id.get_or_insert_with(allocate),
            vertical: *vertical,
            ratio: *ratio,
        })
    }
}

// Include the gaps left by other windows, even temporarily hidden ones.
// A run of adjacent tabs can then return in any order.
fn tab_order<'a>(
    group: NodeId,
    docked: &[Panel],
    windows: impl Iterator<Item = &'a Detached>,
) -> Vec<Panel> {
    let mut floating: Vec<_> = windows
        .filter_map(|w| Some((w.panel, w.origin.filter(|o| o.group == group)?)))
        .collect();
    floating.sort_by_key(|(_, origin)| origin.index);
    let mut order = docked.to_vec();
    // Resolve a contiguous run together. If the left neighbor moved away,
    // the right neighbor still anchors every window in the run.
    for run in floating
        .chunk_by(|(a, left), (b, right)| left.next == Some(*b) && right.previous == Some(*a))
    {
        let first = run[0].1;
        let last = run[run.len() - 1].1;
        let position = |p| order.iter().position(|&tab| tab == p);
        let slot = first
            .previous
            .and_then(position)
            .map(|i| i + 1)
            .or_else(|| last.next.and_then(position))
            .unwrap_or_else(|| first.index.min(order.len()));
        order.splice(slot..slot, run.iter().map(|(panel, _)| *panel));
    }
    order
}

impl Workspace {
    fn live_ids(&self) -> HashSet<NodeId> {
        let mut ids = HashSet::new();
        if let Some(root) = &self.root {
            root.collect_ids(&mut ids);
        }
        ids
    }

    fn origin_groups(&self) -> impl Iterator<Item = NodeId> {
        self.windows
            .iter()
            .chain(&self.hidden_windows)
            .filter_map(|w| Some(w.origin?.group))
    }

    fn reserved_ids(&self) -> HashSet<NodeId> {
        let mut ids = self.live_ids();
        ids.extend(self.origin_groups());
        ids.extend(self.return_splits.iter().map(|s| s.id));
        ids
    }

    // Each collapsed divider has at most one surviving subtree. Resolve from
    // the leaves up, rejecting ambiguous or cyclic links in saved layouts.
    fn split_anchors(&self, live: HashSet<NodeId>) -> Option<HashMap<NodeId, Option<NodeId>>> {
        let mut anchors: HashMap<_, _> = live.into_iter().map(|id| (id, Some(id))).collect();
        for group in self.origin_groups() {
            anchors.entry(group).or_insert(None);
        }
        let mut parents = HashMap::new();
        for split in &self.return_splits {
            if !(0.01..=0.99).contains(&split.ratio)
                || parents.insert(split.first, split).is_some()
                || parents.insert(split.second, split).is_some()
            {
                return None;
            }
        }
        let mut ready: Vec<_> = anchors.keys().copied().collect();
        while let Some(id) = ready.pop() {
            let Some(split) = parents.remove(&id) else {
                continue;
            };
            if parents.contains_key(&split.first) || parents.contains_key(&split.second) {
                continue;
            }
            let first = anchors[&split.first];
            let second = anchors[&split.second];
            if (first.is_some() && second.is_some())
                || anchors.insert(split.id, first.or(second)).is_some()
            {
                return None;
            }
            ready.push(split.id);
        }
        parents.is_empty().then_some(anchors)
    }

    pub(super) fn valid_return_splits(&self, live: HashSet<NodeId>) -> bool {
        self.return_splits.is_empty() || self.split_anchors(live).is_some()
    }

    // An explicit drop or removal can retire the last reference to an
    // anchor. Splice out only the affected divider, keeping outer ones.
    pub(super) fn prune_return_splits(&mut self) {
        if self.return_splits.is_empty() {
            return;
        }
        let mut known = self.reserved_ids();
        while let Some(index) = self
            .return_splits
            .iter()
            .position(|s| !known.contains(&s.first) || !known.contains(&s.second))
        {
            let lost = self.return_splits.swap_remove(index);
            known.remove(&lost.id);
            let survivor = if known.contains(&lost.first) {
                lost.first
            } else {
                lost.second
            };
            for split in &mut self.return_splits {
                if split.first == lost.id {
                    split.first = survivor;
                } else if split.second == lost.id {
                    split.second = survivor;
                }
            }
        }
    }

    // A visible node can stand in for several already collapsed dividers.
    fn outermost(&self, mut id: NodeId) -> NodeId {
        while let Some(parent) = self.return_splits.iter().find(|s| s.contains(id)) {
            id = parent.id;
        }
        id
    }

    pub(super) fn tab_origin(&mut self, panel: Panel) -> Option<TabOrigin> {
        let reserved = self.reserved_ids();
        let mut available = (1..)
            .filter_map(NodeId::new)
            .filter(|id| !reserved.contains(id));
        let mut allocate = || {
            available
                .next()
                .expect("a workspace cannot occupy every node ID")
        };
        let Node::Group { id, tabs, .. } = self.root.as_mut()?.containing(panel)? else {
            return None;
        };
        let group = *id.get_or_insert_with(&mut allocate);
        let order = tab_order(group, tabs, self.windows.iter().chain(&self.hidden_windows));
        let index = order.iter().position(|&p| p == panel)?;
        if tabs.len() == 1
            && let Some(mut split) = self.root.as_mut()?.split_origin(group, &mut allocate)
        {
            split.first = self.outermost(split.first);
            split.second = self.outermost(split.second);
            self.return_splits.push(split);
        }
        Some(TabOrigin {
            group,
            previous: index.checked_sub(1).map(|i| order[i]),
            next: order.get(index + 1).copied(),
            index,
        })
    }

    fn restore_split(&mut self, group: NodeId, panel: Panel) -> bool {
        if self.return_splits.is_empty() {
            return false;
        }
        let Some(anchors) = self.split_anchors(self.live_ids()) else {
            return false;
        };
        // Skip dividers whose two sides are still floating. Whichever side
        // returns next will find the other one in the live tree.
        let mut child = group;
        while let Some(index) = self.return_splits.iter().position(|s| s.contains(child)) {
            let split = self.return_splits[index];
            let Some(anchor) = anchors[&split.id] else {
                child = split.id;
                continue;
            };
            let Some(sibling) = self.root.as_mut().and_then(|n| n.by_id_mut(anchor)) else {
                return false;
            };
            let returning = Node::Group {
                id: Some(group),
                tabs: vec![panel],
                active: panel,
            };
            let (first, second) = if child == split.first {
                (returning, sibling.clone())
            } else {
                (sibling.clone(), returning)
            };
            *sibling = Node::Split {
                id: Some(split.id),
                vertical: split.vertical,
                ratio: split.ratio,
                first: Box::new(first),
                second: Box::new(second),
            };
            self.return_splits.swap_remove(index);
            return true;
        }
        false
    }

    pub(super) fn return_window(&mut self, panel: Panel) {
        // A late close must not reopen a hidden panel or undo an explicit drop.
        let Some(window) = self.windows.iter().find(|w| w.panel == panel) else {
            return;
        };
        self.maximized = None;
        let group = window.origin.map(|o| o.group);
        if let Some(group) = group
            && let Some(Node::Group { tabs, .. }) = self.root.as_ref().and_then(|n| n.by_id(group))
        {
            let order = tab_order(group, tabs, self.windows.iter().chain(&self.hidden_windows));
            let index = order
                .iter()
                .take_while(|&&p| p != panel)
                .filter(|p| tabs.contains(p))
                .count();
            self.apply(Op::Move(panel, Some(tabs[0]), Side::Tab(index)));
            return;
        }
        if let Some(group) = group
            && self.restore_split(group, panel)
        {
            self.windows.retain(|w| w.panel != panel);
            return;
        }
        let side = match panel {
            Transport | Arrangement => Side::Above,
            Inspector | Browser => Side::Left,
            _ => Side::Below,
        };
        self.windows.retain(|w| w.panel != panel);
        self.dock(panel, None, side, false);
        // The first returning member recreates the group for its siblings.
        if let Some(Node::Group { id, .. }) = self.root.as_mut().and_then(|n| n.containing(panel)) {
            *id = group;
        }
    }
}
