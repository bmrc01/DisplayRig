//! Discover displays and publish topology, brightness and power snapshots.
mod brightness_control;
mod configuration;
pub(crate) mod hdr;
mod scaling;
#[cfg(test)]
mod scan_bench;
mod topology;
mod video_modes;

pub(crate) use brightness_control::{BrightnessControl, PowerControl};
#[cfg(any(test, feature = "visual-tests"))]
pub(crate) use configuration::fixture_preview;
pub(crate) use configuration::{Preview, preview, set_hdr};
pub(crate) use scaling::SCALE_PERCENTAGES;
pub(crate) use video_modes::editor_modes;

use crate::profiles::{DisplaySettings, Layout, RefreshRate};
use anyhow::{Result, anyhow, ensure};
use brightness::blocking::{brightness_devices, windows::BrightnessExt};
use scaling::Scaling;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, LazyLock, Mutex};
use topology::{enumerate, source, target};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::ERROR_SUCCESS;

// winuser.h masks/sentinels omitted by the Windows metadata.
const PATH_ACTIVE: u32 = 1;
const PATH_MODE_IDX_INVALID: u32 = u32::MAX;

#[derive(Clone, Debug)]
pub(crate) struct Display {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub is_internal: bool,
    pub unique_active_source: bool,
    pub settings: DisplaySettings,
    scaling: Option<Scaling>,
    pub brightness: Option<u32>,
    pub had_brightness: bool,
    pub sdr_brightness: Option<u32>,
    pub brightness_error: Option<String>,
    pub brightness_control: Option<Arc<BrightnessControl>>,
    pub power_control: Option<Arc<PowerControl>>,
    pub power_on: bool,
}

pub(crate) fn is_internal_output(technology: DISPLAYCONFIG_VIDEO_OUTPUT_TECHNOLOGY) -> bool {
    matches!(
        technology,
        DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
            | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
            | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
            | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
    )
}

impl Display {
    pub fn can_power_off(&self) -> bool {
        self.active && !self.is_internal && self.unique_active_source
    }

    pub fn scale_options(&self) -> &'static [u32] {
        if self.active {
            self.scaling.map(Scaling::options).unwrap_or_default()
        } else {
            &SCALE_PERCENTAGES
        }
    }

    #[cfg(debug_assertions)]
    pub(crate) fn store_fixture(
        id: &str,
        name: &str,
        active: bool,
        settings: DisplaySettings,
        brightness: Option<u32>,
        sdr_brightness: Option<u32>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            active,
            is_internal: false,
            unique_active_source: active,
            settings,
            scaling: Some(Scaling::preview_default()),
            brightness,
            had_brightness: brightness.is_some(),
            sdr_brightness,
            brightness_error: None,
            brightness_control: None,
            power_control: None,
            power_on: true,
        }
    }

    #[cfg(test)]
    pub fn power_eligible(&self) -> bool {
        self.power_control.is_some() && self.power_on
    }
}

// Fixtures are used only by the isolated popover preview; no monitor I/O.
#[cfg(any(test, debug_assertions))]
pub(crate) fn preview_displays() -> Vec<Display> {
    [
        ("preview-1", "Dell UltraSharp", 70, false),
        ("preview-2", "Laptop display", 45, true),
    ]
    .into_iter()
    .map(|(id, name, level, is_internal)| Display {
        id: id.into(),
        name: name.into(),
        active: true,
        is_internal,
        unique_active_source: true,
        settings: DisplaySettings::default(),
        scaling: None,
        brightness: Some(level),
        had_brightness: true,
        sdr_brightness: None,
        brightness_error: None,
        brightness_control: None,
        power_control: None,
        power_on: true,
    })
    .collect()
}

pub(crate) struct Snapshot {
    pub displays: Vec<Display>,
    pub active: Option<Layout>,
    pub power_complete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VideoMode {
    pub width: u32,
    pub height: u32,
    pub rate: RefreshRate,
    pub nominal: bool,
}

type Endpoint = (i32, u32, u32);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct PowerIdentity {
    id: String,
    source: Endpoint,
    target: Endpoint,
    output_technology: i32,
}

impl PowerIdentity {
    fn new(id: &str, path: &DISPLAYCONFIG_PATH_INFO) -> Self {
        Self {
            id: id.to_ascii_lowercase(),
            source: source(path),
            target: target(path),
            output_technology: path.targetInfo.outputTechnology.0,
        }
    }
}

#[derive(Default)]
struct PowerCache {
    topology: Vec<PowerIdentity>,
    supported: BTreeMap<PowerIdentity, bool>,
}

impl PowerCache {
    fn set_topology(&mut self, signature: Vec<PowerIdentity>) {
        if self.topology != signature {
            self.topology = signature;
            self.supported.clear();
        }
    }
}

static POWER_CACHE: LazyLock<Mutex<PowerCache>> =
    LazyLock::new(|| Mutex::new(PowerCache::default()));

#[derive(Default)]
struct DisplayPaths {
    displays: BTreeMap<String, (Display, Vec<DISPLAYCONFIG_PATH_INFO>)>,
    active_paths: Vec<(Endpoint, Endpoint)>,
    unidentified_active: bool,
}

impl DisplayPaths {
    fn active_layout(&self) -> Result<Layout> {
        ensure!(!self.unidentified_active, tr!("identify_error"));
        Ok(self
            .displays
            .values()
            .filter(|(display, _)| display.active)
            .map(|(display, _)| (display.id.clone(), display.settings))
            .collect())
    }
}

pub(crate) struct ProfileState {
    pub active: Layout,
    pub connected: BTreeSet<String>,
}

impl ProfileState {
    pub fn available(&self, layout: &Layout) -> bool {
        !layout.is_empty() && layout.keys().all(|id| self.connected.contains(id))
    }
}

pub(crate) fn profile_state() -> Result<ProfileState> {
    let topology = enumerate(QDC_ALL_PATHS)?;
    Ok(ProfileState {
        active: topology.active_layout()?,
        connected: topology.displays.into_keys().collect(),
    })
}

pub(crate) fn current_layout() -> Result<Layout> {
    let layout = enumerate(QDC_ONLY_ACTIVE_PATHS)?.active_layout()?;
    ensure!(!layout.is_empty(), tr!("windows_no_active"));
    Ok(layout)
}

pub(crate) fn scan() -> Result<Snapshot> {
    scan_internal(|| false, None::<fn(Snapshot)>, true)
}

// Deliver topology and brightness before querying the optional power controls.
pub(crate) fn scan_with_preview(
    need_power: impl Fn() -> bool,
    preview: impl Fn(Snapshot),
) -> Result<Snapshot> {
    scan_internal(need_power, Some(preview), true)
}

pub(crate) fn scan_power_with_preview(
    need_power: impl Fn() -> bool,
    preview: impl Fn(Snapshot),
) -> Result<Snapshot> {
    scan_internal(need_power, Some(preview), false)
}

pub(crate) fn recover_brightness(ids: &BTreeSet<String>) -> Result<Vec<Display>> {
    let mut topology = enumerate(QDC_ALL_PATHS)?;
    populate_brightness(&mut topology.displays, &topology.active_paths, |id| {
        ids.contains(id)
    });
    Ok(topology
        .displays
        .into_values()
        .map(|(display, _)| display)
        .collect())
}

fn populate_brightness(
    displays: &mut BTreeMap<String, (Display, Vec<DISPLAYCONFIG_PATH_INFO>)>,
    active_paths: &[(Endpoint, Endpoint)],
    wanted: impl Fn(&str) -> bool,
) {
    for device in brightness_devices().flatten() {
        let Ok(id) = device.device_path() else {
            continue;
        };
        if let Some((display, paths)) = displays.get_mut(&id.to_ascii_lowercase())
            && display.active
            && wanted(&display.id)
        {
            let direct = paths
                .iter()
                .find(|path| path.flags & PATH_ACTIVE != 0)
                .and_then(|path| {
                    // In a cloned desktop the source name does not identify a unique target.
                    (active_paths
                        .iter()
                        .filter(|(endpoint, _)| *endpoint == source(path))
                        .count()
                        == 1)
                        .then(|| BrightnessControl::external(path, display.settings.mode?, &id))
                        .flatten()
                });
            let (control, level) = match direct {
                Some(result) => result,
                None => match BrightnessControl::compatible(device) {
                    Ok(result) => result,
                    Err(error) => {
                        display.brightness_error = Some(format!("{error:#}"));
                        continue;
                    }
                },
            };
            display.brightness_error = None;
            display.brightness = Some(level);
            display.had_brightness = true;
            display.brightness_control = Some(Arc::new(control));
        }
    }
}

fn scan_internal(
    need_power: impl Fn() -> bool,
    preview: Option<impl Fn(Snapshot)>,
    read_brightness: bool,
) -> Result<Snapshot> {
    let topology = enumerate(QDC_ALL_PATHS)?;
    let active = topology.active_layout().ok();
    let signature = power_topology_signature(&topology);
    let active_paths = topology.active_paths;
    let mut displays = topology.displays;
    if read_brightness {
        populate_brightness(&mut displays, &active_paths, |_| true);
    }
    {
        let mut cache = POWER_CACHE
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache.set_topology(signature);
    }

    // Reuse read-only capability results only for the exact active target path.
    // PowerControl stores identity, never an OS handle; actions reopen and
    // revalidate the target immediately before sending D6=05.
    let candidates: Vec<_> = displays
        .values()
        .filter_map(|(display, paths)| {
            if !display.active {
                return None;
            }
            let path = *paths.iter().find(|path| path.flags & PATH_ACTIVE != 0)?;
            if is_internal_output(path.targetInfo.outputTechnology)
                || active_paths
                    .iter()
                    .filter(|(endpoint, _)| *endpoint == source(&path))
                    .count()
                    != 1
            {
                return None;
            }
            Some((
                PowerIdentity::new(&display.id, &path),
                path,
                display.settings.mode?,
            ))
        })
        .collect();

    let mut pending = Vec::new();
    let power_requested = need_power();
    let mut power_complete = false;
    if power_requested {
        for (identity, path, mode) in candidates {
            let cached = {
                let cache = POWER_CACHE
                    .lock()
                    .unwrap_or_else(|poison| poison.into_inner());
                cache.supported.get(&identity).copied()
            };
            match cached {
                Some(true) => {
                    pending.push((identity, path, mode, true));
                }
                Some(false) => {}
                None => pending.push((identity, path, mode, false)),
            }
        }
        power_complete = pending.is_empty();
    }
    if let Some(preview) = &preview {
        preview(Snapshot {
            displays: displays
                .values()
                .map(|(display, _)| display.clone())
                .collect(),
            active: active.clone(),
            power_complete,
        });
    }

    // Probe only cache misses, after brightness is published. Each result is
    // cached by target identity and the full active topology signature.
    let pending_count = pending.len();
    let mut completed = 0;
    for (identity, path, mode, capability_cached) in pending {
        if !need_power() {
            break;
        }
        let result = if capability_cached {
            PowerControl::read_on(&path, mode, &identity.id, &need_power)
                .map(|power_on| (true, power_on))
        } else {
            PowerControl::probe(&path, mode, &identity.id, &need_power)
        };
        let Some((capability_supported, power_on)) = result else {
            break;
        };
        if !capability_cached {
            POWER_CACHE
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .supported
                .insert(identity.clone(), capability_supported);
        }
        if let Some((display, _)) = displays.get_mut(&identity.id) {
            display.power_control =
                capability_supported.then(|| Arc::new(PowerControl::new(identity)));
            display.power_on = capability_supported && power_on;
        }
        completed += 1;
        power_complete = completed == pending_count && need_power();
        if need_power()
            && let Some(preview) = &preview
        {
            preview(Snapshot {
                displays: displays
                    .values()
                    .map(|(display, _)| display.clone())
                    .collect(),
                active: active.clone(),
                power_complete,
            });
        }
    }
    power_complete = power_requested && need_power();
    Ok(Snapshot {
        displays: displays.into_values().map(|(display, _)| display).collect(),
        active,
        power_complete,
    })
}

fn power_topology_signature(topology: &DisplayPaths) -> Vec<PowerIdentity> {
    let mut signature: Vec<_> = topology
        .displays
        .values()
        .flat_map(|(display, paths)| {
            paths
                .iter()
                .filter(|path| path.flags & PATH_ACTIVE != 0)
                .map(|path| PowerIdentity::new(&display.id, path))
        })
        .collect();
    let known: BTreeSet<_> = signature
        .iter()
        .map(|identity| (identity.source, identity.target))
        .collect();
    signature.extend(
        topology
            .active_paths
            .iter()
            .filter(|(source, target)| !known.contains(&(*source, *target)))
            .map(|(source, target)| PowerIdentity {
                id: String::new(),
                source: *source,
                target: *target,
                output_technology: -1,
            }),
    );
    signature.sort();
    signature.dedup();
    signature
}

fn utf16(value: &[u16]) -> String {
    String::from_utf16_lossy(value.split(|&unit| unit == 0).next().unwrap_or_default())
}

fn check(status: i32) -> Result<()> {
    if status == ERROR_SUCCESS.0 as i32 {
        Ok(())
    } else {
        Err(anyhow!(std::io::Error::from_raw_os_error(status)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn power_availability_cache_is_retained_only_for_the_same_topology_identity() {
        let first = PowerIdentity {
            id: "display-a".into(),
            source: (1, 2, 3),
            target: (4, 5, 6),
            output_technology: 7,
        };
        let changed = PowerIdentity {
            id: "display-b".into(),
            ..first.clone()
        };
        let mut cache = PowerCache::default();
        cache.set_topology(vec![first.clone()]);
        cache.supported.insert(first.clone(), true);
        cache.set_topology(vec![first.clone()]);
        assert_eq!(cache.supported.get(&first), Some(&true));
        cache.set_topology(vec![changed]);
        assert!(cache.supported.is_empty());
    }

    #[test]
    fn power_readback_alone_never_makes_a_monitor_eligible() {
        let mut display = preview_displays().remove(0);
        assert!(!display.power_eligible());
        let identity = PowerIdentity {
            id: display.id.clone(),
            source: (1, 2, 3),
            target: (4, 5, 6),
            output_technology: 7,
        };
        display.power_control = Some(Arc::new(PowerControl::new(identity)));
        display.power_on = false;
        assert!(!display.power_eligible());
        display.power_on = true;
        assert!(display.power_eligible());
    }

    #[test]
    fn internal_and_non_unique_displays_cannot_power_off() {
        let mut displays = preview_displays();
        assert!(displays[0].can_power_off());
        assert!(!displays[1].can_power_off());
        displays[0].unique_active_source = false;
        assert!(!displays[0].can_power_off());
        displays[0].unique_active_source = true;
        displays[0].active = false;
        assert!(!displays[0].can_power_off());
    }
}
