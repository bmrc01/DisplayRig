//! Enumerate available resolutions and refresh rates for the profile editor.
use super::{PATH_ACTIVE, VideoMode, check, enumerate, utf16};
use crate::profiles::RefreshRate;
use anyhow::Result;
use std::collections::BTreeMap;
use std::mem::size_of;
use windows::Win32::Devices::Display::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_MODE_DESC, DXGI_MODE_ROTATION_ROTATE90,
    DXGI_MODE_ROTATION_ROTATE270, DXGI_MODE_SCANLINE_ORDER_PROGRESSIVE,
    DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED,
};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ENUM_MODES_SCALING, IDXGIFactory1, IDXGIOutput,
};
use windows::Win32::Graphics::Gdi::{
    DEVMODEW, DM_INTERLACED, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW,
};
use windows::core::PCWSTR;

pub(crate) fn editor_modes() -> Result<BTreeMap<String, Vec<VideoMode>>> {
    let topology = enumerate(QDC_ALL_PATHS)?;
    let dxgi = dxgi_modes_by_source();
    Ok(topology
        .displays
        .into_iter()
        .map(|(id, (_, paths))| (id, video_modes(&paths, &dxgi)))
        .collect())
}

fn is_progressive(flags: u32) -> bool {
    flags & DM_INTERLACED.0 == 0
}

#[test]
fn skips_interlaced_modes_even_with_other_flags() {
    assert!(is_progressive(0));
    assert!(is_progressive(1));
    assert!(!is_progressive(2));
    assert!(!is_progressive(3));
}

fn dxgi_modes_by_source() -> BTreeMap<String, Vec<VideoMode>> {
    let mut by_source = BTreeMap::new();
    // SAFETY: Standard DXGI 1.1 factory creation without pointers or lifetime hazards.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
        return by_source;
    };
    for adapter_idx in 0.. {
        // SAFETY: EnumAdapters1 returns DXGI_ERROR_NOT_FOUND at end of list.
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(adapter_idx) }) else {
            break;
        };
        for output_idx in 0.. {
            // SAFETY: EnumOutputs returns DXGI_ERROR_NOT_FOUND at end of list.
            let Ok(output) = (unsafe { adapter.EnumOutputs(output_idx) }) else {
                break;
            };
            if let Some((name, modes)) = dxgi_output_modes(&output) {
                by_source.insert(name, modes);
            }
        }
    }
    by_source
}

fn dxgi_output_modes(output: &IDXGIOutput) -> Option<(String, Vec<VideoMode>)> {
    // SAFETY: GetDesc writes into a valid stack DXGI_OUTPUT_DESC.
    let desc = unsafe { output.GetDesc() }.ok()?;
    let name = utf16(&desc.DeviceName).to_ascii_uppercase();
    if name.is_empty() {
        return None;
    }
    let rotated = matches!(
        desc.Rotation,
        DXGI_MODE_ROTATION_ROTATE90 | DXGI_MODE_ROTATION_ROTATE270
    );
    let mut count = 0u32;
    // SAFETY: Querying mode count with null destination buffer.
    unsafe {
        output.GetDisplayModeList(
            DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_ENUM_MODES_SCALING,
            &mut count,
            None,
        )
    }
    .ok()?;
    if count == 0 {
        return None;
    }
    let mut raw = vec![DXGI_MODE_DESC::default(); count as usize];
    // SAFETY: `raw` has length `count` as returned above.
    unsafe {
        output.GetDisplayModeList(
            DXGI_FORMAT_R8G8B8A8_UNORM,
            DXGI_ENUM_MODES_SCALING,
            &mut count,
            Some(raw.as_mut_ptr()),
        )
    }
    .ok()?;
    raw.truncate(count as usize);
    let mut modes = Vec::with_capacity(raw.len());
    for mode in raw {
        if !matches!(
            mode.ScanlineOrdering,
            DXGI_MODE_SCANLINE_ORDER_PROGRESSIVE | DXGI_MODE_SCANLINE_ORDER_UNSPECIFIED
        ) {
            continue;
        }
        let (mut width, mut height) = (mode.Width, mode.Height);
        if rotated {
            std::mem::swap(&mut width, &mut height);
        }
        if width > 0
            && height > 0
            && mode.RefreshRate.Numerator > 0
            && mode.RefreshRate.Denominator > 0
        {
            modes.push(VideoMode {
                width,
                height,
                rate: RefreshRate {
                    numerator: mode.RefreshRate.Numerator,
                    denominator: mode.RefreshRate.Denominator,
                },
                nominal: false,
            });
        }
    }
    (!modes.is_empty()).then_some((name, modes))
}

fn video_modes(
    paths: &[DISPLAYCONFIG_PATH_INFO],
    dxgi: &BTreeMap<String, Vec<VideoMode>>,
) -> Vec<VideoMode> {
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
    // Enumerate modes only for an active path so a candidate source shared
    // with another monitor cannot supply its modes.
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
            let source_key = utf16(&name.viewGdiDeviceName).to_ascii_uppercase();
            if let Some(dxgi_modes) = dxgi.get(&source_key) {
                modes.extend_from_slice(dxgi_modes);
                return modes;
            }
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
                if !is_progressive(unsafe { mode.Anonymous2.dmDisplayFlags }) {
                    continue;
                }
                // SAFETY: The same display mode provides the orientation.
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

#[cfg(test)]
#[test]
#[ignore = "desktop diagnostic: prints enumerated DXGI modes without changing display settings"]
fn diagnose_editor_modes_read_only() {
    let topology = enumerate(QDC_ALL_PATHS).expect("enumerate displays");
    let modes = editor_modes().expect("enumerate editor modes");
    for (id, (display, _)) in &topology.displays {
        if !display.active {
            continue;
        }
        let Some(current) = display.settings.mode else {
            continue;
        };
        let mut rates: Vec<_> = modes
            .get(id)
            .into_iter()
            .flatten()
            .filter(|m| (m.width, m.height) == (current.width, current.height))
            .map(|m| (m.rate.hz(), m.rate.numerator, m.rate.denominator, m.nominal))
            .collect();
        rates.sort_by(|a, b| b.0.total_cmp(&a.0));
        rates.dedup_by(|a, b| (a.0 - b.0).abs() < 0.005);
        println!("{} ({}x{}):", display.name, current.width, current.height);
        for (hz, n, d, nom) in rates {
            println!("  {hz:.3} Hz ({n}/{d}, nominal={nom})");
        }
    }
}
