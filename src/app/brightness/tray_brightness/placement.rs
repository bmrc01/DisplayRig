//! Taskbar anchoring, DPI conversion and cache identity.
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};

use super::{BODY_PADDING, FOOTER_HEIGHT, MARGIN, ROW_GAP, ROW_HEIGHT, TRAY_GAP, WIDTH};
use gpui::{App, Bounds, DisplayId, Pixels, point, px, size};
use tray_icon::Rect;
use windows::Win32::Foundation::RECT;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) struct PlacementKey {
    anchor: (i32, i32, i32, i32),
    display: Option<u64>,
    scale_bits: u32,
    bounds_bits: [u32; 4],
}

impl PlacementKey {
    pub(super) fn scale(&self) -> f32 {
        f32::from_bits(self.scale_bits)
    }
}

pub(super) fn placement_key(
    anchor: Rect,
    display: Option<DisplayId>,
    scale: f32,
    bounds: Bounds<Pixels>,
) -> PlacementKey {
    PlacementKey {
        anchor: (
            anchor.position.x as i32,
            anchor.position.y as i32,
            anchor.size.width as i32,
            anchor.size.height as i32,
        ),
        display: display.map(u64::from),
        scale_bits: scale.to_bits(),
        bounds_bits: [
            bounds.origin.x.as_f32().to_bits(),
            bounds.origin.y.as_f32().to_bits(),
            bounds.size.width.as_f32().to_bits(),
            bounds.size.height.as_f32().to_bits(),
        ],
    }
}

pub(super) fn height(rows: usize) -> Pixels {
    px(FOOTER_HEIGHT
        + 2. * BODY_PADDING
        // One DIP border on each edge of the outer panel and ScrollViewer.
        + 4.
        + rows as f32 * ROW_HEIGHT
        + rows.saturating_sub(1) as f32 * ROW_GAP)
}

pub(super) fn placement(
    anchor: Rect,
    desired_height: Pixels,
    cx: &App,
) -> Option<(DisplayId, Bounds<Pixels>, f32, TrayEdge)> {
    let left = anchor.position.x as i32;
    let top = anchor.position.y as i32;
    let rect = RECT {
        left,
        top,
        right: left + anchor.size.width as i32,
        bottom: top + anchor.size.height as i32,
    };
    let mut monitor_info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: The rectangle and monitor info are initialized and valid for the calls.
    let monitor = unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) };
    if !unsafe { GetMonitorInfoW(monitor, &mut monitor_info) }.as_bool() {
        return None;
    }
    let id = DisplayId::new(monitor.0 as u64);
    let display = cx
        .displays()
        .into_iter()
        .find(|display| display.id() == id)?;
    let physical_width = (monitor_info.rcMonitor.right - monitor_info.rcMonitor.left) as f32;
    let scale = display.bounds().size.width.as_f32() / physical_width;
    let anchor = Bounds::new(
        point(px(rect.left as f32 * scale), px(rect.top as f32 * scale)),
        size(
            px((rect.right - rect.left) as f32 * scale),
            px((rect.bottom - rect.top) as f32 * scale),
        ),
    );
    Some((
        id,
        anchored_bounds(
            anchor,
            display.bounds(),
            display.visible_bounds(),
            desired_height,
        ),
        scale,
        tray_edge(anchor, display.bounds(), display.visible_bounds()),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrayEdge {
    Bottom,
    Top,
    Left,
    Right,
}

impl TrayEdge {
    pub(super) fn entrance_offset(self, distance: i32) -> (i32, i32) {
        match self {
            Self::Bottom => (0, distance),
            Self::Top => (0, -distance),
            Self::Left => (-distance, 0),
            Self::Right => (distance, 0),
        }
    }
}

fn tray_edge(icon: Bounds<Pixels>, monitor: Bounds<Pixels>, work: Bounds<Pixels>) -> TrayEdge {
    let center = icon.center();
    // Prefer the inset closest to the icon. If an auto-hidden taskbar reserves
    // no work area, use the nearest physical monitor edge instead.
    let edges = [
        (
            monitor.bottom() - work.bottom(),
            (monitor.bottom() - center.y).abs(),
        ),
        (work.top() - monitor.top(), (center.y - monitor.top()).abs()),
        (
            work.left() - monitor.left(),
            (center.x - monitor.left()).abs(),
        ),
        (
            monitor.right() - work.right(),
            (monitor.right() - center.x).abs(),
        ),
    ];
    let has_inset = edges.iter().any(|(inset, _)| *inset > px(0.));
    let side = edges
        .iter()
        .enumerate()
        .filter(|(_, (inset, _))| !has_inset || *inset > px(0.))
        .min_by(|(_, (_, a)), (_, (_, b))| a.as_f32().total_cmp(&b.as_f32()))
        .map(|(index, _)| index)
        .unwrap_or_default();
    [
        TrayEdge::Bottom,
        TrayEdge::Top,
        TrayEdge::Left,
        TrayEdge::Right,
    ][side]
}

pub(super) fn anchored_bounds(
    icon: Bounds<Pixels>,
    monitor: Bounds<Pixels>,
    work: Bounds<Pixels>,
    desired_height: Pixels,
) -> Bounds<Pixels> {
    let margin = px(MARGIN).min(work.size.width.min(work.size.height) / 4.);
    let gap = px(TRAY_GAP).min(margin);
    let edge = tray_edge(icon, monitor, work);
    let (xm, ym) = match edge {
        TrayEdge::Bottom | TrayEdge::Top => (margin, gap),
        TrayEdge::Left | TrayEdge::Right => (gap, margin),
    };
    let width = px(WIDTH).min(work.size.width - 2. * xm);
    let height = desired_height.min(work.size.height - 2. * ym);
    let center = icon.center();
    let (x, y) = match edge {
        TrayEdge::Top => (center.x - width / 2., icon.bottom().max(work.top()) + gap),
        TrayEdge::Left => (icon.right().max(work.left()) + gap, center.y - height / 2.),
        TrayEdge::Right => (
            icon.left().min(work.right()) - width - gap,
            center.y - height / 2.,
        ),
        TrayEdge::Bottom => (
            center.x - width / 2.,
            icon.top().min(work.bottom()) - height - gap,
        ),
    };
    Bounds::new(
        point(
            x.clamp(work.left() + xm, work.right() - width - xm),
            y.clamp(work.top() + ym, work.bottom() - height - ym),
        ),
        size(width, height),
    )
}

#[cfg(test)]
mod tests {
    use super::PlacementKey;
    fn key() -> PlacementKey {
        PlacementKey {
            anchor: (100, 200, 24, 24),
            display: Some(7),
            scale_bits: 1.25f32.to_bits(),
            bounds_bits: [
                10.0f32.to_bits(),
                20.0f32.to_bits(),
                356.0f32.to_bits(),
                240.0f32.to_bits(),
            ],
        }
    }

    #[test]
    fn exact_placement_reuses_only_when_all_inputs_match() {
        let original = key();
        assert_eq!(original, key());
        let mut changed = key();
        changed.anchor.0 += 1;
        assert_ne!(original, changed);
        let mut changed = key();
        changed.display = Some(8);
        assert_ne!(original, changed);
        let mut changed = key();
        changed.scale_bits = 1.5f32.to_bits();
        assert_ne!(original, changed);
        let mut changed = key();
        changed.bounds_bits[2] = 357.0f32.to_bits();
        assert_ne!(original, changed);
    }
}
