use super::{BTreeMap, BTreeSet, INPUT, Network, OUTPUT};
use crate::identifier;
use sha2::{Digest, Sha256};

impl Network {
    /// Copy a validated chain onto another strip. Project-wide occupancy and
    /// the availability of pinned resources must be checked at edit time.
    pub fn instantiate(
        &self,
        id: &str,
        source: &str,
        target: Option<&str>,
    ) -> Result<Network, String> {
        self.validate()?;
        if self.nodes.is_empty() {
            return Err("A removal request cannot be used as a template.".into());
        }
        if !identifier(id)
            || !identifier(source)
            || target.is_some_and(|to| !identifier(to) || to == source)
        {
            return Err("Use valid IDs and distinct source and target tracks.".into());
        }
        let mut reserved: BTreeSet<&str> = self.owned_ids().collect();
        reserved.insert(self.source.as_str());
        reserved.extend(self.target.as_deref());
        reserved.insert(source);
        reserved.extend(target);
        if !reserved.insert(id) {
            return Err("Supply a fresh network ID for the copy.".into());
        }

        // Bound the repeated portion even for 128-byte network IDs. Number in
        // old ID order so permuting declarations cannot change the main branch.
        let prefix = if id.len() <= 16 {
            id.to_owned()
        } else {
            format!("n{:x}", Sha256::digest(id.as_bytes()))[..17].to_owned()
        };
        let mut names = BTreeMap::new();
        for node in &self.nodes {
            names.insert(&node.id, 'n');
            if let Some(device) = &node.device {
                names.insert(&device.instance_id, 'p');
            }
        }
        for edge in &self.edges {
            names.insert(&edge.id, 'e');
        }
        for group in &self.groups {
            names.insert(&group.id, 'g');
        }
        let mut next = 0;
        let mut mapped = BTreeMap::new();
        for (old, kind) in names {
            loop {
                next += 1;
                let candidate = format!("{prefix}_{kind}{next:03}");
                if !reserved.contains(candidate.as_str()) {
                    mapped.insert(old.as_str(), candidate);
                    break;
                }
            }
        }

        let mut copy = self.clone();
        copy.id = id.into();
        copy.source = source.into();
        copy.target = target.map(str::to_owned);
        for node in &mut copy.nodes {
            node.id = mapped[node.id.as_str()].clone();
            if let Some(device) = &mut node.device {
                device.instance_id = mapped[device.instance_id.as_str()].clone();
            }
        }
        for edge in &mut copy.edges {
            edge.id = mapped[edge.id.as_str()].clone();
            if edge.from != INPUT {
                edge.from = mapped[edge.from.as_str()].clone();
            }
            if edge.to != OUTPUT {
                edge.to = mapped[edge.to.as_str()].clone();
            }
        }
        for group in &mut copy.groups {
            group.id = mapped[group.id.as_str()].clone();
            for member in &mut group.nodes {
                *member = mapped[member.as_str()].clone();
            }
        }
        copy.validate()?;
        Ok(copy)
    }
}
