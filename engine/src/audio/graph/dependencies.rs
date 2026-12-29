//! Build channel levels and ordered mix inputs on the control thread.

#[derive(Default)]
pub(super) struct Dependencies {
    /// Channel slots grouped by longest upstream path, in slot order within each level.
    pub(super) levels: Vec<Vec<usize>>,
    /// Each destination reads (source slot, output index) pairs in serial mix order.
    pub(super) incoming: Vec<Vec<(usize, usize)>>,
    pub(super) master: Vec<(usize, usize)>,
}

impl Dependencies {
    pub(super) fn compile(channels: &[super::Channel]) -> Self {
        Self::from_targets(
            channels
                .iter()
                .map(|channel| channel.outputs.iter().map(|output| output.target)),
        )
    }

    pub(super) fn from_targets<T: IntoIterator<Item = Option<usize>>>(
        targets: impl ExactSizeIterator<Item = T>,
    ) -> Self {
        let mut depth = vec![0; targets.len()];
        let mut levels: Vec<Vec<usize>> = Vec::new();
        let mut incoming = vec![Vec::new(); targets.len()];
        let mut master = Vec::new();

        // Slots are topologically sorted, so every producer has already updated this depth.
        for (source, outputs) in targets.enumerate() {
            let level = depth[source];
            if level == levels.len() {
                levels.push(Vec::new());
            }
            levels[level].push(source);

            // Traversing levels here would change floating-point addition order at joins.
            for (index, target) in outputs.into_iter().enumerate() {
                if let Some(target) = target {
                    debug_assert!(source < target);
                    depth[target] = depth[target].max(level + 1);
                    incoming[target].push((source, index));
                } else {
                    master.push((source, index));
                }
            }
        }
        Self {
            levels,
            incoming,
            master,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Dependencies;

    #[test]
    fn empty_graph_has_no_levels_or_inputs() {
        let plan = Dependencies::compile(&[]);
        assert!(plan.levels.is_empty());
        assert!(plan.incoming.is_empty());
        assert!(plan.master.is_empty());
    }

    #[test]
    fn independent_branches_share_levels_across_nonconsecutive_slots() {
        let targets = [
            vec![Some(1)],
            vec![Some(2)],
            vec![None],
            vec![Some(4)],
            vec![None],
            vec![],
        ];
        let plan = Dependencies::from_targets(targets.into_iter());
        assert_eq!(plan.levels, [vec![0, 3, 5], vec![1, 4], vec![2]]);
        assert!(plan.incoming[5].is_empty());
        assert_eq!(plan.master, [(2, 0), (4, 0)]);
    }

    #[test]
    fn joins_and_master_keep_serial_order_and_parallel_edges() {
        // Slot 2 runs a level earlier than slot 1 but must contribute after it.
        let targets = [
            vec![Some(1), Some(3), None],
            vec![Some(3), None, Some(3), None],
            vec![None, Some(3)],
            vec![None],
        ];
        let plan = Dependencies::from_targets(targets.into_iter());
        assert_eq!(plan.levels, [vec![0, 2], vec![1], vec![3]]);
        assert_eq!(plan.incoming[1], [(0, 0)]);
        assert_eq!(plan.incoming[3], [(0, 1), (1, 0), (1, 2), (2, 1)]);
        assert_eq!(plan.master, [(0, 2), (1, 1), (1, 3), (2, 0), (3, 0)]);
    }

    #[test]
    fn long_chain_has_one_slot_per_level() {
        const COUNT: usize = 4096;
        let targets = (0..COUNT).map(|i| [(i + 1 < COUNT).then_some(i + 1)]);
        let plan = Dependencies::from_targets(targets);
        assert_eq!(plan.levels.len(), COUNT);
        for (slot, level) in plan.levels.iter().enumerate() {
            assert_eq!(level.as_slice(), [slot]);
        }
        assert_eq!(plan.master, [(COUNT - 1, 0)]);
    }
}
