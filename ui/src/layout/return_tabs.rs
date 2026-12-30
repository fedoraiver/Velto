//! A floating window keeps its place in one group, even when splits collapse.
use super::*;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
pub(super) struct TabOrigin {
    group: GroupId,
    previous: Option<Panel>,
    next: Option<Panel>,
    index: usize,
}

impl Detached {
    pub(super) fn valid_origin(&self, library: &Library) -> bool {
        let neighbor = |p| p != self.panel && library.contains(p);
        match self.origin {
            Some(origin) => {
                self.previous_tab.is_none()
                    && origin.previous.is_none_or(neighbor)
                    && origin.next.is_none_or(neighbor)
                    && (origin.previous.is_none() || origin.previous != origin.next)
            }
            None => self.previous_tab.is_none_or(neighbor),
        }
    }

    pub(super) fn forget_neighbor(&mut self, panel: Panel) {
        if self.previous_tab == Some(panel) {
            self.previous_tab = None;
        }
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
    fn group_tabs(&self, group: GroupId) -> Option<&[Panel]> {
        match self {
            Self::Group { id, tabs, .. } => (*id == Some(group)).then_some(tabs),
            Self::Split { first, second, .. } => {
                first.group_tabs(group).or_else(|| second.group_tabs(group))
            }
        }
    }
}

// Include the gaps left by other windows, even temporarily hidden ones.
// A run of adjacent tabs can then return in any order.
fn tab_order<'a>(
    group: GroupId,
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
    // Allocate on first detach. An absent group still owns its ID while a
    // window refers to it, so a new split cannot redirect an old return.
    fn available_group_id(&self) -> GroupId {
        (1..)
            .filter_map(GroupId::new)
            .find(|&group| {
                self.root
                    .as_ref()
                    .is_none_or(|n| n.group_tabs(group).is_none())
                    && self
                        .windows
                        .iter()
                        .chain(&self.hidden_windows)
                        .all(|w| w.origin.is_none_or(|o| o.group != group))
            })
            .expect("a workspace cannot occupy every group ID")
    }

    pub(super) fn tab_origin(&mut self, panel: Panel) -> Option<TabOrigin> {
        let available = self.available_group_id();
        let Node::Group { id, tabs, .. } = self.root.as_mut()?.containing(panel)? else {
            return None;
        };
        let group = *id.get_or_insert(available);
        let order = tab_order(group, tabs, self.windows.iter().chain(&self.hidden_windows));
        let index = order.iter().position(|&p| p == panel)?;
        Some(TabOrigin {
            group,
            previous: index.checked_sub(1).map(|i| order[i]),
            next: order.get(index + 1).copied(),
            index,
        })
    }

    pub(super) fn return_window(&mut self, panel: Panel) {
        // A late close must not reopen a hidden panel or undo an explicit drop.
        let Some(window) = self.windows.iter().find(|w| w.panel == panel) else {
            return;
        };
        self.maximized = None;
        let group = window.origin.map(|o| o.group);
        if let Some(group) = group
            && let Some(tabs) = self.root.as_ref().and_then(|n| n.group_tabs(group))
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
        if let Some(anchor) = window.previous_tab
            && self.root.as_ref().is_some_and(|n| n.contains(anchor))
        {
            self.apply(Op::Move(panel, Some(anchor), Side::Center));
            return;
        }
        let side = match panel {
            Transport | Arrangement => Side::Above,
            Inspector | Browser => Side::Left,
            _ => Side::Below,
        };
        self.apply(Op::Move(panel, None, side));
        // The first returning member recreates the group for its siblings.
        if let Some(Node::Group { id, .. }) = self.root.as_mut().and_then(|n| n.containing(panel)) {
            *id = group;
        }
    }
}
