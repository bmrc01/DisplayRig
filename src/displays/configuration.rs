//! Apply and verify a temporary display layout, then commit or restore it.
#[cfg(any(test, feature = "visual-tests"))]
use super::preview_displays;
use super::{
    DisplayPaths, Endpoint, PATH_ACTIVE, PATH_MODE_IDX_INVALID, check, enumerate, hdr, scaling,
    source, target, topology,
};
use crate::profiles::{
    DesktopMode, DisplaySettings, Layout, RefreshRate, layout_matches, topology_matches,
};
use anyhow::{Context, Result, ensure};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::POINTL;

struct Configuration {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

impl Configuration {
    fn capture() -> Result<Self> {
        let (paths, modes) = topology::query_paths(QDC_ONLY_ACTIVE_PATHS)?;
        ensure!(!paths.is_empty(), "Windows reported no active displays.");
        Ok(Self { paths, modes })
    }

    fn apply(&self, persist: bool) -> Result<()> {
        let flags = if persist {
            SDC_APPLY | SDC_SAVE_TO_DATABASE
        } else {
            SDC_APPLY
        };
        set_config(&self.paths, &self.modes, flags)
    }
}

pub(crate) struct Preview {
    previous: Option<Configuration>,
    current: Option<Configuration>,
    scaling_changes: Vec<ScaleChange>,
    hdr_changes: Vec<HdrChange>,
    pub layout: Layout,
    pub(crate) confirmation_position: Option<(i32, i32)>,
}

/// Prefer a newly enabled display, then a changed display, then the primary.
fn confirmation_position(before: &Layout, after: &Layout) -> Option<(i32, i32)> {
    after
        .iter()
        .filter_map(|(id, settings)| {
            let mode = settings.mode?;
            if mode.width == 0 || mode.height == 0 {
                return None;
            }
            let rank = match before.get(id) {
                None => 0,
                Some(old) if old != settings => 1,
                Some(_) => 2,
            };
            let center = (
                mode.x.saturating_add((mode.width / 2) as i32),
                mode.y.saturating_add((mode.height / 2) as i32),
            );
            Some(((rank, (mode.x, mode.y) != (0, 0), id), center))
        })
        .min_by(|a, b| a.0.cmp(&b.0))
        .map(|(_, center)| center)
}

impl Preview {
    pub fn commit(&self) -> Result<()> {
        // Windows saves DPI changes when set. Only the previewed topology needs committing.
        if let Some(current) = &self.current
            && let Err(error) = current.apply(true)
        {
            self.restore().with_context(|| {
                format!("Could not keep changes. {error:#}. Could not restore the previous display settings")
            })?;
            return Err(error
                .context("Could not keep changes. The previous display settings were restored."));
        }
        Ok(())
    }

    pub fn restore(&self) -> Result<()> {
        restore(
            self.previous.as_ref(),
            &self.scaling_changes,
            &self.hdr_changes,
        )
    }
}

// The driver's first read after SetDisplayConfig can precede HDMI identity
// discovery. Retry only the readback, never the write. The old configuration
// remains available for rollback if the requested state cannot be verified.
const DISPLAY_READBACK_DELAYS_MS: [u64; 5] = [50, 100, 200, 350, 500];

fn verify_display_state(
    requested: &Layout,
    verify_settings: bool,
    delays_ms: &[u64],
    mut read: impl FnMut() -> Result<DisplayPaths>,
) -> Result<(DisplayPaths, Layout)> {
    let mut delays = delays_ms.iter();
    loop {
        let result = read().and_then(|topology| {
            let layout = topology.active_layout()?;
            ensure!(
                topology_matches(requested, &layout),
                "Windows applied a different display layout."
            );
            ensure!(
                !verify_settings || layout_matches(requested, &layout),
                "Windows applied different display settings."
            );
            Ok((topology, layout))
        });
        match (result, delays.next()) {
            (Ok(verified), _) => return Ok(verified),
            (Err(error), None) => return Err(error),
            (Err(_), Some(delay_ms)) => std::thread::sleep(Duration::from_millis(*delay_ms)),
        }
    }
}

pub(crate) fn preview(enabled: &Layout) -> Result<Option<Preview>> {
    ensure!(!enabled.is_empty(), "Keep at least one display enabled.");
    let topology = enumerate(QDC_ALL_PATHS)?;
    let active = topology.active_layout()?;
    if layout_matches(enabled, &active) {
        return Ok(None);
    }

    let mut previous = None;
    let mut scaling_changes = Vec::new();
    let mut hdr_changes = Vec::new();
    let result = (|| {
        let topology_changed = !topology_matches(enabled, &active);
        let updated;
        let (topology, mut layout) = if topology_changed {
            let (paths, modes) = build_paths(enabled, &topology)?;
            set_config(&paths, &modes, SDC_VALIDATE)
                .context("Windows rejected this display configuration")?;
            previous = Some(Configuration::capture()?);
            set_config(&paths, &modes, SDC_APPLY)
                .context("Windows could not apply the display configuration")?;
            let (readback, layout) =
                verify_display_state(enabled, false, &DISPLAY_READBACK_DELAYS_MS, || {
                    enumerate(QDC_ONLY_ACTIVE_PATHS)
                })?;
            updated = readback;
            (&updated, layout)
        } else {
            (&topology, active.clone())
        };
        for change in plan_scaling(enabled, topology)? {
            scaling::set(change.source, change.requested)
                .context("Windows could not apply the display scale")?;
            scaling_changes.push(change);
        }
        for (id, settings) in enabled {
            let Some(requested) = settings.hdr_enabled else {
                continue;
            };
            let (target, state) = active_hdr(topology, id)?;
            if state.active != requested {
                state.set(target, requested).with_context(|| {
                    format!(
                        "Windows could not change HDR for {}.",
                        topology.displays[id].0.name
                    )
                })?;
                hdr_changes.push(HdrChange {
                    id: id.clone(),
                    previous: state.preference,
                });
            }
        }
        if !scaling_changes.is_empty() || !hdr_changes.is_empty() {
            (_, layout) = verify_display_state(enabled, true, &DISPLAY_READBACK_DELAYS_MS, || {
                enumerate(QDC_ONLY_ACTIVE_PATHS)
            })?;
        }
        ensure!(
            layout_matches(enabled, &layout),
            "Windows applied different display settings."
        );
        let current = topology_changed.then(Configuration::capture).transpose()?;
        Ok((current, layout))
    })();
    match result {
        Ok((current, layout)) => Ok(Some(Preview {
            previous,
            current,
            scaling_changes,
            hdr_changes,
            confirmation_position: confirmation_position(&active, &layout),
            layout,
        })),
        Err(error) => {
            if previous.is_none() && scaling_changes.is_empty() && hdr_changes.is_empty() {
                return Err(error);
            }
            restore(previous.as_ref(), &scaling_changes, &hdr_changes).with_context(|| {
                format!("{error:#} Windows could not restore the previous display settings")
            })?;
            Err(error.context("The display change was reverted"))
        }
    }
}

struct HdrChange {
    id: String,
    previous: bool,
}

fn active_hdr(
    topology: &DisplayPaths,
    id: &str,
) -> Result<(DISPLAYCONFIG_PATH_TARGET_INFO, hdr::State)> {
    let (display, paths) = topology
        .displays
        .get(id)
        .context("The HDR display disconnected.")?;
    let target = paths
        .iter()
        .find(|path| path.flags & PATH_ACTIVE != 0)
        .context("The HDR display has no active path.")?
        .targetInfo;
    let state = hdr::read(target).with_context(|| {
        format!(
            "HDR is unavailable for {} in this display mode.",
            display.name
        )
    })?;
    Ok((target, state))
}

pub(crate) fn set_hdr(id: &str, enabled: bool) -> Result<()> {
    let topology = enumerate(QDC_ONLY_ACTIVE_PATHS)?;
    let (target, state) = active_hdr(&topology, id)?;
    if state.active == enabled {
        return Ok(());
    }
    state
        .set(target, enabled)
        .context("Windows could not switch HDR")?;
    for delay in DISPLAY_READBACK_DELAYS_MS {
        std::thread::sleep(Duration::from_millis(delay));
        if hdr::read(target).is_some_and(|state| state.active == enabled) {
            return Ok(());
        }
    }
    HdrChange {
        id: id.to_owned(),
        previous: state.preference,
    }
    .restore()
    .context("HDR switching failed and Windows could not restore the previous preference")?;
    anyhow::bail!("Windows did not activate the requested HDR mode.")
}

impl HdrChange {
    fn restore(&self) -> Result<()> {
        // Re-resolve the monitor identity in case Windows reassigned target IDs.
        let topology = enumerate(QDC_ONLY_ACTIVE_PATHS)?;
        let (target, state) = active_hdr(&topology, &self.id)?;
        state.set(target, self.previous)?;
        for delay in DISPLAY_READBACK_DELAYS_MS {
            if hdr::read(target).is_some_and(|state| state.preference == self.previous) {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(delay));
        }
        ensure!(
            hdr::read(target).is_some_and(|state| state.preference == self.previous),
            "Windows did not restore the previous HDR preference."
        );
        Ok(())
    }
}

struct ScaleChange {
    source: DISPLAYCONFIG_PATH_SOURCE_INFO,
    previous: i32,
    requested: i32,
    already_applied: bool,
}

fn plan_scaling(enabled: &Layout, topology: &DisplayPaths) -> Result<Vec<ScaleChange>> {
    let mut by_source: BTreeMap<Endpoint, ScaleChange> = BTreeMap::new();
    for (id, settings) in enabled {
        let Some(percent) = settings.scale_percent else {
            continue;
        };
        let (display, paths) = &topology.displays[id];
        let path = paths
            .iter()
            .find(|path| path.flags & PATH_ACTIVE != 0)
            .context("The display has no active path for scaling.")?;
        let scaling = display.scaling.with_context(|| {
            format!(
                "Windows did not report scaling options for {}.",
                display.name
            )
        })?;
        let requested = scaling.relative(percent).with_context(|| {
            format!(
                "{percent}% scaling is unavailable for {} in this display mode.",
                display.name
            )
        })?;
        let change = by_source.entry(source(path)).or_insert(ScaleChange {
            source: path.sourceInfo,
            previous: scaling.current_relative(),
            requested,
            already_applied: scaling.current() == percent,
        });
        ensure!(
            change.requested == requested,
            "Mirrored displays must use the same scale."
        );
    }
    Ok(by_source
        .into_values()
        .filter(|change| !change.already_applied)
        .collect())
}

fn restore(
    previous: Option<&Configuration>,
    scaling_changes: &[ScaleChange],
    hdr_changes: &[HdrChange],
) -> Result<()> {
    let mut errors = Vec::new();
    let mut primary_cause: Option<anyhow::Error> = None;
    let mut record = |label: &str, error: anyhow::Error| {
        errors.push(format!("{label} {error:#}"));
        if primary_cause.is_none() {
            primary_cause = Some(error);
        }
    };
    // The old topology may disable a newly activated TV.
    for change in hdr_changes.iter().rev() {
        if let Err(error) = change.restore() {
            record("Could not restore HDR.", error);
        }
    }
    // Undo DPI changes while their sources still refer to the previewed displays.
    for change in scaling_changes.iter().rev() {
        if let Err(error) = scaling::set(change.source, change.previous) {
            record("Could not restore display scaling.", error);
        }
    }
    if let Some(previous) = previous
        && let Err(error) = previous.apply(false)
    {
        record("Could not restore the previous layout.", error);
    }
    if let Some(cause) = primary_cause {
        return Err(cause.context(errors.join(" ")));
    }
    Ok(())
}

fn build_paths(
    enabled: &Layout,
    topology: &DisplayPaths,
) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    let mut selected: Vec<_> = enabled
        .iter()
        .map(|(id, settings)| {
            let (display, candidates) = topology
                .displays
                .get(id)
                .context("A selected display is disconnected. Reconnect it and try again.")?;
            Ok((
                candidates,
                DisplaySettings {
                    orientation: settings.orientation.or(display.settings.orientation),
                    ..*settings
                },
            ))
        })
        .collect::<Result<_>>()?;

    // Keep active paths in Windows' priority order, then append new paths. The
    // active path order determines which display Windows prefers as primary.
    let priority = |path: &DISPLAYCONFIG_PATH_INFO| {
        topology
            .active_paths
            .iter()
            .position(|&active| active == (source(path), target(path)))
            .unwrap_or(usize::MAX)
    };
    selected.sort_by_key(|(candidates, settings)| {
        (
            !settings.mode.is_some_and(DesktopMode::is_primary),
            priority(&candidates[0]),
        )
    });

    // Mirrored targets share a desktop mode and must route through one source.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, (_, settings)) in selected.iter().enumerate() {
        if let Some(mode) = settings.mode
            && let Some(group) = groups
                .iter_mut()
                .find(|group| selected[group[0]].1.mode == Some(mode))
        {
            group.push(index);
        } else {
            groups.push(vec![index]);
        }
    }
    let choices: Vec<_> = groups
        .iter()
        .map(|group| {
            selected[group[0]]
                .0
                .iter()
                .map(source)
                .filter(|key| {
                    group[1..]
                        .iter()
                        .all(|&index| selected[index].0.iter().any(|path| source(path) == *key))
                })
                .collect()
        })
        .collect();
    let sources =
        assign_sources(&choices).context("Windows cannot route this combination of displays.")?;
    let mut paths = Vec::with_capacity(selected.len());
    let mut modes = Vec::new();
    for (group, assigned_source) in groups.into_iter().zip(sources) {
        let mut mode_index = PATH_MODE_IDX_INVALID;
        for index in group {
            let (candidates, settings) = selected[index];
            let mut path = *candidates
                .iter()
                .find(|path| source(path) == assigned_source)
                .context("The selected display path is unavailable.")?;
            if let Some(mode) = settings.mode
                && mode_index == PATH_MODE_IDX_INVALID
            {
                mode_index = modes.len() as u32;
                modes.push(DISPLAYCONFIG_MODE_INFO {
                    infoType: DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE,
                    id: path.sourceInfo.id,
                    adapterId: path.sourceInfo.adapterId,
                    Anonymous: DISPLAYCONFIG_MODE_INFO_0 {
                        sourceMode: DISPLAYCONFIG_SOURCE_MODE {
                            width: mode.width,
                            height: mode.height,
                            pixelFormat: DISPLAYCONFIG_PIXELFORMAT_32BPP,
                            position: POINTL {
                                x: mode.x,
                                y: mode.y,
                            },
                        },
                    },
                });
            }
            path.flags = PATH_ACTIVE;
            path.sourceInfo.Anonymous.modeInfoIdx = mode_index;
            path.targetInfo.Anonymous.modeInfoIdx = PATH_MODE_IDX_INVALID;
            if let Some(rotation) = settings.orientation {
                path.targetInfo.rotation = rotation.into();
            }
            if let Some(rate) = settings.refresh_rate {
                set_refresh_rate(&mut path.targetInfo, rate);
            } else if settings.mode.is_some() {
                // Let Windows pick a compatible rate for an explicit source mode.
                path.targetInfo.refreshRate = DISPLAYCONFIG_RATIONAL::default();
                path.targetInfo.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED;
            }
            paths.push(path);
        }
    }
    Ok((paths, modes))
}

fn set_refresh_rate(target: &mut DISPLAYCONFIG_PATH_TARGET_INFO, rate: RefreshRate) {
    target.refreshRate = DISPLAYCONFIG_RATIONAL {
        Numerator: rate.numerator,
        Denominator: rate.denominator,
    };
    // Inactive paths have no scan-line ordering. Windows rejects that
    // placeholder when a refresh rate is explicitly supplied.
    if target.scanLineOrdering == DISPLAYCONFIG_SCANLINE_ORDERING_UNSPECIFIED {
        target.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_PROGRESSIVE;
    }
}

fn set_config(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    modes: &[DISPLAYCONFIG_MODE_INFO],
    flags: SET_DISPLAY_CONFIG_FLAGS,
) -> Result<()> {
    // SAFETY: Both arrays remain initialized for the call. Invalid indexes
    // ask Windows to select compatible modes for omitted source or target data.
    let (modes, flags) = if modes.is_empty() {
        (None, flags | SDC_ALLOW_CHANGES)
    } else {
        (Some(modes), flags)
    };
    unsafe {
        check(SetDisplayConfig(
            Some(paths),
            modes,
            flags | SDC_USE_SUPPLIED_DISPLAY_CONFIG,
        ))
    }
}

/// Match each target to a unique source so that Windows extends the desktop.
/// Try an unused source first to preserve existing paths when possible.
fn assign_sources(choices: &[Vec<Endpoint>]) -> Option<Vec<Endpoint>> {
    fn place(
        target: usize,
        choices: &[Vec<Endpoint>],
        owners: &mut BTreeMap<Endpoint, usize>,
        visited: &mut BTreeSet<Endpoint>,
    ) -> bool {
        if let Some(&free) = choices[target]
            .iter()
            .find(|source| !owners.contains_key(source))
        {
            owners.insert(free, target);
            return true;
        }
        for &source in &choices[target] {
            if visited.insert(source) && place(owners[&source], choices, owners, visited) {
                owners.insert(source, target);
                return true;
            }
        }
        false
    }

    let mut owners = BTreeMap::new();
    for target in 0..choices.len() {
        if !place(target, choices, &mut owners, &mut BTreeSet::new()) {
            return None;
        }
    }
    let mut assignment = vec![(0, 0, 0); choices.len()];
    for (source, target) in owners {
        assignment[target] = source;
    }
    Some(assignment)
}

#[cfg(any(test, feature = "visual-tests"))]
pub(crate) fn fixture_preview(enabled: &Layout) -> Result<Option<Preview>> {
    let mut topology = DisplayPaths::default();
    for (index, display) in preview_displays().into_iter().enumerate() {
        let mut path = DISPLAYCONFIG_PATH_INFO::default();
        path.sourceInfo.id = index as u32;
        path.targetInfo.id = index as u32;
        path.flags = PATH_ACTIVE;
        topology.active_paths.push((source(&path), target(&path)));
        topology
            .displays
            .insert(display.id.clone(), (display, vec![path]));
    }
    let active = topology.active_layout()?;
    if layout_matches(enabled, &active) {
        return Ok(None);
    }
    let (paths, _) = build_paths(enabled, &topology)?;
    ensure!(paths.len() == enabled.len(), "unexpected routing");
    // No saved configuration or scaling changes: commit and restore have no OS work.
    Ok(Some(Preview {
        previous: None,
        current: None,
        scaling_changes: Vec::new(),
        hdr_changes: Vec::new(),
        layout: enabled.clone(),
        confirmation_position: confirmation_position(&active, enabled),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::Orientation;

    #[test]
    fn confirmation_prefers_new_output_even_when_it_is_not_primary() {
        let display = |x, y, width, height| DisplaySettings {
            mode: Some(DesktopMode {
                x,
                y,
                width,
                height,
            }),
            ..Default::default()
        };
        let desk = display(0, 0, 1920, 1080);
        let tv = display(-3840, 40, 3840, 2160);
        let before = Layout::from([("desk".into(), desk)]);
        let after = Layout::from([("desk".into(), desk), ("tv".into(), tv)]);
        assert_eq!(confirmation_position(&before, &after), Some((-1920, 1120)));
        let tv_only = Layout::from([("tv".into(), display(0, 0, 3840, 2160))]);
        assert_eq!(confirmation_position(&before, &tv_only), Some((1920, 1080)));
    }

    #[test]
    fn confirmation_prefers_the_existing_output_whose_mode_changed() {
        let display = |x, width| DisplaySettings {
            mode: Some(DesktopMode {
                x,
                y: 0,
                width,
                height: 1080,
            }),
            ..Default::default()
        };
        let before = Layout::from([
            ("desk".into(), display(0, 1920)),
            ("tv".into(), display(1920, 1920)),
        ]);
        let mut after = before.clone();
        after.insert("tv".into(), display(1920, 3840));
        assert_eq!(confirmation_position(&before, &after), Some((3840, 540)));
    }

    fn observed_display(name: &str) -> DisplayPaths {
        let mut display = preview_displays().remove(0);
        display.id = name.into();
        display.active = true;
        let mut snapshot = DisplayPaths::default();
        snapshot
            .displays
            .insert(display.id.clone(), (display, Vec::new()));
        snapshot
    }

    #[test]
    fn waits_for_hdr_after_the_layout_is_active() {
        let snapshot = |enabled| {
            let mut topology = observed_display("tv");
            topology
                .displays
                .get_mut("tv")
                .unwrap()
                .0
                .settings
                .hdr_enabled = Some(enabled);
            topology
        };
        let requested = snapshot(true).active_layout().unwrap();
        assert!(verify_display_state(&requested, false, &[], || Ok(snapshot(false))).is_ok());
        assert!(verify_display_state(&requested, true, &[], || Ok(snapshot(false))).is_err());
        let mut reads = [false, true].into_iter();
        verify_display_state(&requested, true, &[0], || {
            Ok(snapshot(reads.next().unwrap()))
        })
        .unwrap();
        assert!(reads.next().is_none());
    }

    #[test]
    fn waits_for_the_tv_id_after_windows_switches_outputs() {
        let requested = observed_display("tv").active_layout().unwrap();
        let mut snapshots = [
            DisplayPaths {
                unidentified_active: true,
                ..Default::default()
            },
            observed_display("desk"),
            observed_display("tv"),
        ]
        .into_iter();
        let (_, actual) = verify_display_state(&requested, false, &[0, 0], || {
            Ok(snapshots.next().expect("must stop after matching TV"))
        })
        .unwrap();
        assert_eq!(actual, requested);
    }

    #[test]
    fn never_accepts_an_unidentified_or_wrong_display_after_retrying() {
        let requested = observed_display("tv").active_layout().unwrap();
        let mut attempts = 0;
        let error = verify_display_state(&requested, false, &[0, 0], || {
            attempts += 1;
            if attempts == 1 {
                return Ok(observed_display("desk"));
            }
            let mut snapshot = observed_display("tv");
            snapshot.unidentified_active = true;
            Ok(snapshot)
        })
        .err()
        .expect("an unknown active output must still fail");
        assert_eq!(attempts, 3);
        assert!(error.to_string().contains("could not identify"));
    }

    #[test]
    fn explicit_refresh_rate_sets_scan_order_for_an_inactive_path() {
        let rate = RefreshRate {
            numerator: 144_001,
            denominator: 1_000,
        };
        let mut target = DISPLAYCONFIG_PATH_TARGET_INFO::default();
        set_refresh_rate(&mut target, rate);
        assert_eq!(target.refreshRate.Numerator, rate.numerator);
        assert_eq!(target.refreshRate.Denominator, rate.denominator);
        assert_eq!(
            target.scanLineOrdering,
            DISPLAYCONFIG_SCANLINE_ORDERING_PROGRESSIVE
        );
        target.scanLineOrdering = DISPLAYCONFIG_SCANLINE_ORDERING_INTERLACED;
        set_refresh_rate(&mut target, rate);
        assert_eq!(
            target.scanLineOrdering,
            DISPLAYCONFIG_SCANLINE_ORDERING_INTERLACED
        );
    }

    #[test]
    fn orientation_only_change_requires_apply() {
        let configured = |orientation| {
            Layout::from([(
                "monitor".into(),
                DisplaySettings {
                    orientation,
                    ..Default::default()
                },
            )])
        };
        let landscape = configured(Some(Orientation::Landscape));
        let portrait = configured(Some(Orientation::Portrait));
        let legacy = configured(None);
        assert!(!layout_matches(&portrait, &landscape));
        assert!(layout_matches(&portrait, &portrait));
        assert!(layout_matches(&legacy, &landscape));
    }

    #[test]
    fn reassigns_a_flexible_target_to_free_a_required_source() {
        let a = (0, 0, 1);
        let b = (0, 0, 2);
        assert_eq!(assign_sources(&[vec![a, b], vec![a]]), Some(vec![b, a]));
    }

    #[test]
    fn rejects_unroutable_display_sets() {
        let a = (0, 0, 1);
        assert_eq!(assign_sources(&[vec![a], vec![a]]), None);
    }
}
