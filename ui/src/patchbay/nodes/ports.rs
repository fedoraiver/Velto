use super::*;
use std::sync::Arc;

pub(super) fn interactive(rect: Rect) -> bool {
    rect.width() >= 76. && rect.height() >= 42.
}

pub(crate) fn outlet(rect: Rect, main: bool) -> Pos2 {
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
        .label(target, view.zh)
        .unwrap_or_else(|| format!("{} · {target}", tr(view.zh, "Unavailable input")))
}

pub(super) struct Board<'a> {
    pub rects: &'a HashMap<String, Rect>,
    pub transform: TSTransform,
    pub pins: Vec<Pin>,
    pub paths: Arc<Vec<paths::Path>>,
}

type Cache = (Id, Arc<Vec<paths::Path>>);

pub(super) struct Sample {
    key: Id,
    router: paths::Router,
    paths: Vec<paths::Path>,
    pending: Vec<(usize, Pos2, Pos2, paths::Lane)>,
}

impl Sample {
    fn finish(mut self) -> Vec<paths::Path> {
        for (i, from, to, lane) in self.pending {
            self.paths[i] = self.router.route(from, to, lane);
        }
        self.paths
    }
}

impl<'a> Board<'a> {
    fn sockets(
        view: &View<'_>,
        rects: &HashMap<String, Rect>,
        cables: &[Cable],
        transform: TSTransform,
    ) -> (Id, Vec<Pin>) {
        let mut pins = Vec::new();
        let mut key = view.snapshot;
        let mut unavailable: HashMap<&str, Vec<String>> = HashMap::new();
        for c in cables {
            // A pending high bus has no committed pin yet.
            if c.mode() == Mode::Sidechain && view.inputs.pin(&c.target).is_none() {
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
        (key, pins)
    }

    fn routes(
        key: Id,
        rects: &HashMap<String, Rect>,
        cables: &[Cable],
        pins: &[Pin],
        stride: usize,
    ) -> Sample {
        let mut router = paths::Router::new(rects);
        let mut lanes = paths::Lanes::default();
        let mut paths = Vec::with_capacity(cables.len());
        let mut pending = Vec::new();
        let targets: HashMap<_, _> = pins
            .iter()
            .flat_map(|pin| pin.targets.iter().map(move |id| (id.as_str(), pin.at)))
            .collect();
        for (i, c) in cables.iter().enumerate() {
            let (Some(&rect), Some(&at)) =
                (rects.get(&c.line.source), targets.get(c.target.as_str()))
            else {
                paths.push(paths::Path::new(Vec::new()));
                continue;
            };
            let from = outlet(rect, c.mode() == Mode::Output);
            // Resolve every lane in document order once. The winner keeps
            // both the sampled paths and the router's clearance guides.
            let lane = lanes.next(from, at);
            if i % stride == (i / stride) % stride {
                paths.push(router.route(from, at, lane));
            } else {
                pending.push((i, from, at, lane));
                paths.push(paths::Path::new(Vec::new()));
            }
        }
        Sample {
            key,
            router,
            paths,
            pending,
        }
    }

    pub fn sample(
        view: &View<'_>,
        rects: &HashMap<String, Rect>,
        cables: &[Cable],
    ) -> (f32, Sample) {
        let (key, pins) = Self::sockets(view, rects, cables, TSTransform::IDENTITY);
        let stride = cables.len().div_ceil(48).max(1);
        let sample = Self::routes(key, rects, cables, &pins, stride);
        let mut worst = 0_f32;
        let mut sum = 0.;
        for path in &sample.paths {
            let cost = path.cost();
            worst = worst.max(cost);
            sum += cost;
        }
        // Do not let many clear cables hide one deeply buried line.
        let count = sample.paths.len() - sample.pending.len();
        let score = 0.6 * worst + 0.4 * sum / count.max(1) as f32;
        (score, sample)
    }

    pub fn new(
        ui: &Ui,
        view: &View<'_>,
        rects: &'a HashMap<String, Rect>,
        cables: &[Cable],
        transform: TSTransform,
        samples: Vec<Sample>,
    ) -> Self {
        let (key, pins) = Self::sockets(view, rects, cables, transform);
        let cache = view.owner.with("node-paths");
        let paths = ui
            .data(|d| d.get_temp::<Cache>(cache))
            .filter(|(id, _)| *id == key)
            .map(|(_, p)| p)
            .unwrap_or_else(|| {
                let sample = samples
                    .into_iter()
                    .find(|s| s.key == key)
                    .unwrap_or_else(|| Self::routes(key, rects, cables, &pins, 1));
                let p = Arc::new(sample.finish());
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

    // Only move the displayed centerline during a transition. This never
    // searches the obstacle grid or evicts the committed hit geometry.
    pub fn moving<'b>(
        &self,
        view: &View<'_>,
        rects: &'b HashMap<String, Rect>,
        cables: &[Cable],
    ) -> Board<'b> {
        let transform = self.transform;
        let (_, pins) = Self::sockets(view, rects, cables, transform);
        let targets: HashMap<_, _> = pins
            .iter()
            .flat_map(|pin| pin.targets.iter().map(move |id| (id.as_str(), pin.at)))
            .collect();
        let paths = cables
            .iter()
            .zip(self.paths.iter())
            .map(|(c, path)| {
                let (Some(&rect), Some(&at)) =
                    (rects.get(&c.line.source), targets.get(c.target.as_str()))
                else {
                    return paths::Path::new(Vec::new());
                };
                path.follow(outlet(rect, c.mode() == Mode::Output), at)
            })
            .collect();
        Board {
            rects,
            transform,
            pins,
            paths: Arc::new(paths),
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
