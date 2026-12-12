//! Enumerate available resolutions and refresh rates for the profile editor.
use super::{PATH_ACTIVE, VideoMode, check, enumerate};
use crate::profiles::RefreshRate;
use anyhow::Result;
use std::collections::BTreeMap;
use std::mem::size_of;
use windows::Win32::Devices::Display::*;
use windows::Win32::Graphics::Gdi::{DEVMODEW, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW};
use windows::core::PCWSTR;

pub(crate) fn editor_modes() -> Result<BTreeMap<String, Vec<VideoMode>>> {
    let topology = enumerate(QDC_ALL_PATHS)?;
    Ok(topology
        .displays
        .into_iter()
        .map(|(id, (_, paths))| (id, video_modes(&paths)))
        .collect())
}

fn video_modes(paths: &[DISPLAYCONFIG_PATH_INFO]) -> Vec<VideoMode> {
    let mut modes = Vec::new();
    let target = &paths[0].targetInfo;
    let mut preferred = DISPLAYCONFIG_TARGET_PREFERRED_MODE {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_PREFERRED_MODE,
            size: size_of::<DISPLAYCONFIG_TARGET_PREFERRED_MODE>() as u32,
            adapterId: target.adapterId,
            id: target.id,
        },
        ..Default::default()
    };
    // SAFETY: The header is the first field of the writable preferred-mode packet.
    let packet = std::ptr::from_mut(&mut preferred).cast();
    if check(unsafe { DisplayConfigGetDeviceInfo(packet) }).is_ok() {
        let sync = preferred.targetMode.targetVideoSignalInfo.vSyncFreq;
        if preferred.width > 0 && preferred.height > 0 && sync.Numerator > 0 && sync.Denominator > 0
        {
            modes.push(VideoMode {
                width: preferred.width,
                height: preferred.height,
                rate: RefreshRate {
                    numerator: sync.Numerator,
                    denominator: sync.Denominator,
                },
                nominal: false,
            });
        }
    }
    // GDI enumerates modes for a source. Only use an active path so a
    // candidate source shared with another monitor cannot supply its modes.
    if let Some(path) = paths.iter().find(|path| path.flags & PATH_ACTIVE != 0) {
        let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
            header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
                adapterId: path.sourceInfo.adapterId,
                id: path.sourceInfo.id,
            },
            ..Default::default()
        };
        // SAFETY: The header is the first field of the writable source-name packet.
        if check(unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut name).cast()) })
            .is_ok()
        {
            for index in 0.. {
                let mut mode = DEVMODEW {
                    dmSize: size_of::<DEVMODEW>() as u16,
                    ..Default::default()
                };
                // SAFETY: Windows supplied the NUL-terminated GDI name and mode is writable.
                if !unsafe {
                    EnumDisplaySettingsW(
                        PCWSTR(name.viewGdiDeviceName.as_ptr()),
                        ENUM_DISPLAY_SETTINGS_MODE(index),
                        &mut mode,
                    )
                }
                .as_bool()
                {
                    break;
                }
                // SAFETY: EnumDisplaySettingsW returns these fields in the display union.
                let rotation = unsafe { mode.Anonymous1.Anonymous2.dmDisplayOrientation };
                let (mut width, mut height) = (mode.dmPelsWidth, mode.dmPelsHeight);
                if matches!(rotation.0, 1 | 3) {
                    std::mem::swap(&mut width, &mut height);
                }
                if mode.dmBitsPerPel >= 24 && width > 0 && height > 0 && mode.dmDisplayFrequency > 1
                {
                    modes.push(VideoMode {
                        width,
                        height,
                        rate: RefreshRate {
                            numerator: mode.dmDisplayFrequency,
                            denominator: 1,
                        },
                        nominal: true,
                    });
                }
            }
        }
    }
    modes
}
