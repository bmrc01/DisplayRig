//! Read Windows display paths and translate them into profile settings.
use super::scaling::Scaling;
use super::{Display, DisplayPaths, Endpoint, PATH_ACTIVE, check, utf16};
use crate::profiles::{DesktopMode, DisplaySettings, Orientation, RefreshRate};
use anyhow::{Context, Result, bail};
use std::collections::BTreeMap;
use std::mem::size_of;
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, LUID};

pub(super) fn enumerate(flags: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<DisplayPaths> {
    let (paths, modes) = query_paths(flags)?;
    let mut result = DisplayPaths::default();
    let mut names = BTreeMap::new();
    for path in paths {
        let active = path.flags & PATH_ACTIVE != 0;
        if active {
            result.active_paths.push((source(&path), target(&path)));
        }
        if !active && !path.targetInfo.targetAvailable.as_bool() {
            continue;
        }
        let info = names
            .entry(target(&path))
            .or_insert_with(|| identify(&path));
        let Some((id, name)) = info else {
            result.unidentified_active |= active;
            continue;
        };
        let (display, candidates) = result.displays.entry(id.clone()).or_insert_with(|| {
            (
                Display {
                    id: id.clone(),
                    name: name.clone(),
                    active: false,
                    is_internal: false,
                    unique_active_source: false,
                    settings: DisplaySettings::default(),
                    scaling: None,
                    brightness: None,
                    had_brightness: false,
                    sdr_brightness: None,
                    brightness_error: None,
                    brightness_control: None,
                    power_control: None,
                    power_on: false,
                },
                Vec::new(),
            )
        });
        if super::is_internal_output(path.targetInfo.outputTechnology) {
            display.is_internal = true;
        }
        if active {
            display.active = true;
            display.settings = read_settings(&path, &modes);
            display.settings.hdr_enabled =
                super::hdr::read(path.targetInfo).map(|state| state.active);
            if display.settings.hdr_enabled == Some(true) {
                display.sdr_brightness = super::hdr::read_sdr(path.targetInfo).ok();
            }
            display.scaling = Scaling::read(path.sourceInfo).ok();
            display.settings.scale_percent = display.scaling.map(Scaling::current);
        }
        candidates.push(path);
    }
    for (display, candidates) in result.displays.values_mut() {
        if !display.active {
            continue;
        }
        let mut active_candidates = candidates
            .iter()
            .filter(|path| path.flags & PATH_ACTIVE != 0);
        if let Some(path) = active_candidates.next()
            && active_candidates.next().is_none()
        {
            let src = source(path);
            let tgt = target(path);
            display.unique_active_source = result
                .active_paths
                .iter()
                .filter(|(s, t)| *s == src && *t == tgt)
                .count()
                == 1
                && result
                    .active_paths
                    .iter()
                    .filter(|(s, _)| *s == src)
                    .count()
                    == 1;
        }
    }
    Ok(result)
}

fn read_settings(
    path: &DISPLAYCONFIG_PATH_INFO,
    modes: &[DISPLAYCONFIG_MODE_INFO],
) -> DisplaySettings {
    // SAFETY: These paths were queried without virtual-mode awareness, so
    // the unions contain the ordinary mode indexes.
    let (source_index, target_index) = unsafe {
        (
            path.sourceInfo.Anonymous.modeInfoIdx,
            path.targetInfo.Anonymous.modeInfoIdx,
        )
    };
    let mode = modes
        .get(source_index as usize)
        .filter(|mode| mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE)
        .map(|mode| {
            // SAFETY: The type tag identifies the source union field.
            let source = unsafe { mode.Anonymous.sourceMode };
            DesktopMode {
                width: source.width,
                height: source.height,
                x: source.position.x,
                y: source.position.y,
            }
        });
    let mut rate = path.targetInfo.refreshRate;
    if (rate.Numerator == 0 || rate.Denominator == 0)
        && let Some(target) = modes
            .get(target_index as usize)
            .filter(|mode| mode.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_TARGET)
    {
        // SAFETY: The type tag identifies the target union field.
        rate = unsafe { target.Anonymous.targetMode.targetVideoSignalInfo.vSyncFreq };
    }
    DisplaySettings {
        orientation: orientation(path.targetInfo.rotation),
        mode,
        refresh_rate: (rate.Numerator != 0 && rate.Denominator != 0).then_some(RefreshRate {
            numerator: rate.Numerator,
            denominator: rate.Denominator,
        }),
        ..Default::default()
    }
}

fn orientation(value: DISPLAYCONFIG_ROTATION) -> Option<Orientation> {
    match value {
        DISPLAYCONFIG_ROTATION_IDENTITY => Some(Orientation::Landscape),
        DISPLAYCONFIG_ROTATION_ROTATE90 => Some(Orientation::Portrait),
        DISPLAYCONFIG_ROTATION_ROTATE180 => Some(Orientation::LandscapeFlipped),
        DISPLAYCONFIG_ROTATION_ROTATE270 => Some(Orientation::PortraitFlipped),
        _ => None,
    }
}

impl From<Orientation> for DISPLAYCONFIG_ROTATION {
    fn from(value: Orientation) -> Self {
        match value {
            Orientation::Landscape => DISPLAYCONFIG_ROTATION_IDENTITY,
            Orientation::Portrait => DISPLAYCONFIG_ROTATION_ROTATE90,
            Orientation::LandscapeFlipped => DISPLAYCONFIG_ROTATION_ROTATE180,
            Orientation::PortraitFlipped => DISPLAYCONFIG_ROTATION_ROTATE270,
        }
    }
}

pub(super) fn identify(path: &DISPLAYCONFIG_PATH_INFO) -> Option<(String, String)> {
    let mut device = DISPLAYCONFIG_TARGET_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
            size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
            adapterId: path.targetInfo.adapterId,
            id: path.targetInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: The header is the first field of the output struct. Use a
    // pointer to the whole struct because Windows writes past the header.
    let packet = std::ptr::from_mut(&mut device).cast::<DISPLAYCONFIG_DEVICE_INFO_HEADER>();
    check(unsafe { DisplayConfigGetDeviceInfo(packet) }).ok()?;
    let id = utf16(&device.monitorDevicePath).to_ascii_lowercase();
    let name = utf16(&device.monitorFriendlyDeviceName);
    (!id.is_empty()).then(|| {
        let name = if name.is_empty() {
            tr!("numbered_display", number = path.targetInfo.id)
        } else {
            name
        };
        (id, name)
    })
}

pub(super) fn query_paths(
    flags: QUERY_DISPLAY_CONFIG_FLAGS,
) -> Result<(Vec<DISPLAYCONFIG_PATH_INFO>, Vec<DISPLAYCONFIG_MODE_INFO>)> {
    for _ in 0..4 {
        let (mut path_count, mut mode_count) = (0, 0);
        // SAFETY: Both count pointers refer to initialized, writable u32s.
        let status =
            unsafe { GetDisplayConfigBufferSizes(flags, &mut path_count, &mut mode_count) };
        check(status.0 as i32).context(tr!("config_size"))?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); (path_count as usize).max(1)];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); (mode_count as usize).max(1)];
        // SAFETY: The arrays have room for the supplied counts and the
        // topology pointer is null for the query flags used here.
        let status = unsafe {
            QueryDisplayConfig(
                flags,
                &mut path_count,
                paths.as_mut_ptr(),
                &mut mode_count,
                modes.as_mut_ptr(),
                None,
            )
        };
        if status == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        check(status.0 as i32).context(tr!("read_config"))?;
        paths.truncate(path_count as usize);
        modes.truncate(mode_count as usize);
        return Ok((paths, modes));
    }
    bail!(tr!("screens_changed"))
}

pub(super) fn source(path: &DISPLAYCONFIG_PATH_INFO) -> Endpoint {
    endpoint(path.sourceInfo.adapterId, path.sourceInfo.id)
}

pub(super) fn target(path: &DISPLAYCONFIG_PATH_INFO) -> Endpoint {
    endpoint(path.targetInfo.adapterId, path.targetInfo.id)
}

fn endpoint(adapter: LUID, id: u32) -> Endpoint {
    (adapter.HighPart, adapter.LowPart, id)
}
