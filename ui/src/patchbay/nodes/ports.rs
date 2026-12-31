use super::*;
use std::sync::Arc;

pub(super) fn interactive(rect: Rect) -> bool {
    rect.width() >= 76. && rect.height() >= 42.
}

pub(super) fn outlet(rect: Rect, main: bool) -> Pos2 {
    let y = (rect.height() * 0.3).min(36.);
    let separation = (rect.height() * 0.45).min(34.);
    pos2(
        rect.right(),
        rect.top() + y + if main { 0. } else { separation },
    )
}

pub(super) struct Pin {
    pub at: Pos2,
    pub targets: Vec<String>,
    pub enabled: bool,
}

impl Pin {
    pub fn mode(&self) -> Mode {
        if self.targets[0].contains(':') {
            Mode::Sidechain
        } else {
            Mode::Output
        }
    }

    pub fn label(&self, view: &View<'_>) -> String {
        self.targets
            .iter()
            .map(|s| label(view, s))
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn accepts(&self, choices: &HashSet<String>) -> bool {
        self.enabled && self.targets.iter().any(|s| choices.contains(s))
    }
}

pub(super) fn label(view: &View<'_>, target: &str) -> String {
    if target == MASTER {
        return tr(view.zh, "Master");
    }
    if let Some(track) = view.tracks.get(target) {
        return format!("{} · {}", track.name, target);
    }
    view.inputs
        .on(owner(target))
        .iter()
        .find(|pin| pin.address == target)
        .map(|pin| pin.label(view.zh))
        .unwrap_or_else(|| format!("{} · {target}", tr(view.zh, "Unavailable input")))
}

pub(super) struct Board<'a> {
    pub rects: &'a HashMap<String, Rect>,
    pub transform: TSTransform,
    pub pins: Vec<Pin>,
    pub paths: Arc<Vec<paths::Path>>,
}

type Cache = (Id, Arc<Vec<paths::Path>>);

impl<'a> Board<'a> {
    pub fn new(
        ui: &Ui,
        view: &View<'_>,
        rects: &'a HashMap<String, Rect>,
        cables: &[Cable],
        transform: TSTransform,
        moving: bool,
    ) -> Self {
        let mut pins = Vec::new();
        let mut key = view.snapshot;
        let mut unavailable: HashMap<&str, Vec<String>> = HashMap::new();
        for c in cables {
            if c.mode() == Mode::Sidechain && view.inputs.resolve(&c.target).is_none() {
                let missing = unavailable.entry(owner(&c.target)).or_default();
                if !missing.contains(&c.target) {
                    missing.push(c.target.clone());
                }
            }
            key = key.with((&c.line, &c.target));
        }
        // A fresh HashMap can be built on every pass, with a new random seed.
        // Keep both the route cache and tied hit tests independent of that order.
        let mut cards: Vec<_> = rects.iter().collect();
        cards.sort_unstable_by_key(|(id, _)| *id);
        for (id, &rect) in cards {
            key = key.with((
                id,
                rect.left().to_bits(),
                rect.top().to_bits(),
                rect.right().to_bits(),
                rect.bottom().to_bits(),
            ));
            if id != MASTER && !view.tracks.contains_key(id.as_str()) {
                continue;
            }
            let enabled = interactive(transform * rect);
            let at = if id == MASTER {
                rect.left_center()
            } else {
                pos2(rect.left(), outlet(rect, true).y)
            };
            pins.push(Pin {
                at,
                targets: vec![id.clone()],
                enabled,
            });
            let mut inputs: Vec<_> = view
                .inputs
                .on(id)
                .iter()
                .map(|i| i.address.clone())
                .collect();
            inputs.extend(unavailable.remove(id.as_str()).unwrap_or_default());
            // Use a picker for a shared diamond on collapsed cards.
            // Never silently choose the first available bus.
            let space = (rect.bottom() - at.y - 8.).max(0.);
            let rows = ((space / 18.) as usize).max(1);
            let per_row = inputs.len().div_ceil(rows).max(1);
            for (i, targets) in inputs.chunks(per_row).enumerate() {
                let dy = (i + 1) as f32 * (space / rows as f32).min(24.);
                pins.push(Pin {
                    at: at + vec2(0., dy),
                    targets: targets.to_vec(),
                    enabled,
                });
            }
        }
        // A moving frame must not evict the committed hit geometry.
        let cache = view.owner.with(("node-paths", moving));
        let paths = ui
            .data(|d| d.get_temp::<Cache>(cache))
            .filter(|(id, _)| *id == key)
            .map(|(_, p)| p)
            .unwrap_or_else(|| {
                let mut router = paths::Router::new(rects);
                let mut lanes = paths::Lanes::default();
                let targets: HashMap<_, _> = pins
                    .iter()
                    .flat_map(|pin| pin.targets.iter().map(move |id| (id.as_str(), pin.at)))
                    .collect();
                let p: Arc<Vec<_>> = Arc::new(
                    cables
                        .iter()
                        .map(|c| {
                            let (Some(&rect), Some(&at)) =
                                (rects.get(&c.line.source), targets.get(c.target.as_str()))
                            else {
                                return paths::Path::new(Vec::new());
                            };
                            let from = outlet(rect, c.mode() == Mode::Output);
                            router.route(from, at, lanes.next(from, at))
                        })
                        .collect(),
                );
                ui.data_mut(|d| d.insert_temp(cache, (key, Arc::clone(&p))));
                p
            });
        Self {
            rects,
            transform,
            pins,
            paths,
        }
    }

    pub fn preview(&self, cables: &[Cable], line: &Line, from: Pos2, to: Pos2) -> paths::Path {
        // Rewiring keeps a send's place. An added send follows existing
        // cables, just as it does in the staged receipt.
        let mut lanes = paths::Lanes::default();
        for (c, path) in cables.iter().zip(self.paths.iter()) {
            if &c.line == line {
                break;
            }
            if path.points.last() == Some(&to)
                && let Some(&a) = path.points.first()
            {
                lanes.next(a, to);
            }
        }
        paths::Router::new(self.rects).route(from, to, lanes.next(from, to))
    }

    pub fn nearest(&self, pointer: Pos2, clip: Rect) -> Option<&Pin> {
        // Compare in screen points to preserve the magnetic drop tolerance.
        let transform = self.transform;
        let radius = (6.5 * transform.scaling).max(14.);
        self.pins
            .iter()
            .filter(|pin| {
                let at = transform * pin.at;
                pin.enabled && clip.contains(at) && at.distance(pointer) <= radius
            })
            .min_by(|a, b| {
                (transform * a.at)
                    .distance_sq(pointer)
                    .total_cmp(&(transform * b.at).distance_sq(pointer))
            })
    }

    pub fn connected(&self, line: &Line) -> Option<Pos2> {
        let rect = *self.rects.get(&line.source)?;
        interactive(self.transform * rect).then(|| outlet(rect, line.outlet == Outlet::Main))
    }
}
