#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Viewport {
    pub origin: (i32, i32),
    pub bounds: (i32, i32, i32, i32),
}

/// Scroll and desktop placement stay in physical pixels. Only the final
/// window region and point conversions use the HWND's own units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FramePixels {
    physical: (i32, i32),
    logical: (i32, i32),
}

impl FramePixels {
    pub fn new(physical: (i32, i32), logical: (i32, i32)) -> Option<Self> {
        (physical.0 <= 16384
            && physical.1 <= 16384
            && logical.0 > 0
            && logical.1 > 0
            && logical.0 <= physical.0
            && logical.1 <= physical.1)
            .then_some(Self { physical, logical })
    }

    /// Map physical pixel centers. Captured drags can leave any client edge.
    pub fn point(self, x: i16, y: i16) -> [i32; 2] {
        let axis = |p: i16, physical: i32, logical: i32| {
            let center = (2 * i64::from(p) + 1) * i64::from(logical);
            center.div_euclid(2 * i64::from(physical)) as i32
        };
        [
            axis(x, self.physical.0, self.logical.0),
            axis(y, self.physical.1, self.logical.1),
        ]
    }

    /// Windows can quantize a virtualized popup's origin by one physical
    /// pixel. Keep the authorized screen edges fixed relative to the actual
    /// origin. A negative first edge still anchors all the occlusion offsets.
    pub fn rebase(self, view: Viewport, actual: (i32, i32)) -> Option<Viewport> {
        let dx = view.origin.0.checked_sub(actual.0)?;
        let dy = view.origin.1.checked_sub(actual.1)?;
        if dx.unsigned_abs() > u32::from(self.physical.0 != self.logical.0)
            || dy.unsigned_abs() > u32::from(self.physical.1 != self.logical.1)
        {
            return None;
        }
        let (l, t, r, b) = view.bounds;
        Some(Viewport {
            origin: actual,
            bounds: (
                l.checked_add(dx)?,
                t.checked_add(dy)?,
                r.checked_add(dx)?,
                b.checked_add(dy)?,
            ),
        })
    }

    /// Keep only whole logical pixels inside the viewport. Remove every
    /// logical pixel touched by a hole, including fractions at either edge.
    pub fn region(
        self,
        (l, t, r, b): (i32, i32, i32, i32),
        hole: bool,
        guard: i32,
    ) -> (i32, i32, i32, i32) {
        let guard = guard.clamp(0, 16384);
        let edge = |p: i32, physical: i32, logical: i32, up: bool| {
            let scaled = i64::from(p.clamp(0, physical)) * i64::from(logical);
            let bias = if up { physical - 1 } else { 0 };
            let rounded = ((scaled + i64::from(bias)) / i64::from(physical)) as i32;
            (rounded + if up { guard } else { -guard }).clamp(0, logical)
        };
        let x = |p, up| edge(p, self.physical.0, self.logical.0, up);
        let y = |p, up| edge(p, self.physical.1, self.logical.1, up);
        let (left, top) = (x(l, !hole), y(t, !hole));
        (left, top, x(r, hole).max(left), y(b, hole).max(top))
    }
}
