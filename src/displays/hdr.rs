//! Per-target Windows HDR control. The windows crate lacks the 24H2 packets.
use super::{check, topology};
use anyhow::{Context, Result, ensure};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED};

// wingdi.h: DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO_2 and DISPLAYCONFIG_SET_HDR_STATE.
const GET_COLOR_INFO_2: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(15);
const SET_HDR_STATE: DISPLAYCONFIG_DEVICE_INFO_TYPE = DISPLAYCONFIG_DEVICE_INFO_TYPE(16);
const HDR_SUPPORTED: u32 = 1 << 4;
const HDR_USER_ENABLED: u32 = 1 << 5;
const MODE_HDR: u32 = 2;

#[repr(C)]
#[derive(Default)]
struct ColorInfo {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    flags: u32,
    encoding: u32,
    bits_per_channel: u32,
    active_mode: u32,
}

#[repr(C)]
struct SetState {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    enabled: u32,
}

pub(super) struct State {
    pub active: bool,
    pub preference: bool,
    setter: DISPLAYCONFIG_DEVICE_INFO_TYPE,
}

fn header<T>(
    target: DISPLAYCONFIG_PATH_TARGET_INFO,
    kind: DISPLAYCONFIG_DEVICE_INFO_TYPE,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size_of::<T>() as u32,
        adapterId: target.adapterId,
        id: target.id,
    }
}

impl ColorInfo {
    fn state(&self) -> Option<State> {
        (self.flags & HDR_SUPPORTED != 0).then_some(State {
            active: self.active_mode == MODE_HDR,
            preference: self.flags & HDR_USER_ENABLED != 0,
            setter: SET_HDR_STATE,
        })
    }
}

pub(super) fn read(target: DISPLAYCONFIG_PATH_TARGET_INFO) -> Option<State> {
    let mut info = ColorInfo {
        header: header::<ColorInfo>(target, GET_COLOR_INFO_2),
        ..Default::default()
    };
    // SAFETY: Each writable packet starts with its header and reports its full size.
    let status = unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut info).cast()) };
    if status == 0 {
        return info.state();
    }
    if status as u32 != ERROR_INVALID_PARAMETER.0 && status as u32 != ERROR_NOT_SUPPORTED.0 {
        return None;
    }
    let mut legacy = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO {
        header: header::<DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO>(
            target,
            DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
        ),
        ..Default::default()
    };
    // SAFETY: Windows fills the legacy packet, including the 32-bit flag union.
    let status = unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut legacy).cast()) };
    check(status).ok()?;
    // SAFETY: value spans the entire initialized union.
    let flags = unsafe { legacy.Anonymous.value };
    const SUPPORTED: u32 = 1;
    const ENABLED: u32 = 2;
    const WIDE_COLOR_ENFORCED: u32 = 4;
    const FORCE_DISABLED: u32 = 8;
    let active = flags & ENABLED != 0;
    (flags & (SUPPORTED | WIDE_COLOR_ENFORCED | FORCE_DISABLED) == SUPPORTED).then_some(State {
        active,
        preference: active,
        setter: DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
    })
}

impl State {
    pub(super) fn set(&self, target: DISPLAYCONFIG_PATH_TARGET_INFO, enabled: bool) -> Result<()> {
        let packet = SetState {
            header: header::<SetState>(target, self.setter),
            enabled: u32::from(enabled),
        };
        // SAFETY: Both setters take a header followed by a single enable bit.
        check(unsafe { DisplayConfigSetDeviceInfo(std::ptr::from_ref(&packet).cast()) })
    }
}

// Windows maps 0–100% to 80–480 nits, in units of 1/1000 of 80 nits.
fn sdr_percent(raw: u32) -> u32 {
    (raw.clamp(1000, 6000) - 1000 + 25) / 50
}

fn white_level(percent: u32) -> u32 {
    1000 + percent.min(100) * 50
}

fn read_white_level(target: DISPLAYCONFIG_PATH_TARGET_INFO) -> Result<u32> {
    let mut packet = DISPLAYCONFIG_SDR_WHITE_LEVEL {
        header: header::<DISPLAYCONFIG_SDR_WHITE_LEVEL>(
            target,
            DISPLAYCONFIG_DEVICE_INFO_GET_SDR_WHITE_LEVEL,
        ),
        SDRWhiteLevel: 0,
    };
    // SAFETY: Windows writes the initialized packet starting with its header.
    check(unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut packet).cast()) })?;
    ensure!(
        packet.SDRWhiteLevel > 0,
        "SDR content brightness is unavailable."
    );
    Ok(packet.SDRWhiteLevel)
}

pub(super) fn read_sdr(target: DISPLAYCONFIG_PATH_TARGET_INFO) -> Result<u32> {
    read_white_level(target).map(sdr_percent)
}

fn write_white_level(target: DISPLAYCONFIG_PATH_TARGET_INFO, raw: u32) -> Result<()> {
    // Undocumented Windows setter, including the trailing final-value flag.
    // https://stackoverflow.com/questions/74594751/controlling-sdr-content-brightness-programmatically-in-windows-11
    #[repr(C)]
    struct SetWhiteLevel {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        level: u32,
        final_value: u8,
        reserved: [u8; 3],
    }
    let packet = SetWhiteLevel {
        header: header::<SetWhiteLevel>(target, DISPLAYCONFIG_DEVICE_INFO_TYPE(-18)),
        level: raw,
        final_value: 1,
        reserved: [0; 3],
    };
    // SAFETY: The header is first and declares the full initialized packet size.
    check(unsafe { DisplayConfigSetDeviceInfo(std::ptr::from_ref(&packet).cast()) })
        .context("Windows could not set SDR content brightness")
}

fn active_target(id: &str) -> Result<DISPLAYCONFIG_PATH_TARGET_INFO> {
    let (paths, _) = topology::query_paths(QDC_ONLY_ACTIVE_PATHS)?;
    paths
        .iter()
        .find(|path| topology::identify(path).is_some_and(|(name, _)| name == id))
        .map(|path| path.targetInfo)
        .context("The HDR display disconnected.")
}

pub(crate) fn sdr_brightness(id: &str, requested: Option<u32>) -> Result<u32> {
    let target = active_target(id)?;
    ensure!(
        read(target).is_some_and(|state| state.active),
        "HDR is no longer active."
    );
    if let Some(level) = requested {
        write_white_level(target, white_level(level))?;
        return Ok(level.min(100));
    }
    read_sdr(target)
}

pub(crate) struct TrayLevel {
    pub id: String,
    pub active: Option<bool>,
    pub sdr: Option<u32>,
}

pub(crate) fn tray_levels() -> Result<Vec<TrayLevel>> {
    let (paths, _) = topology::query_paths(QDC_ONLY_ACTIVE_PATHS)?;
    let mut levels = Vec::new();
    for path in paths {
        let (id, _) = topology::identify(&path).context("Waiting for display identification.")?;
        let active = read(path.targetInfo).map(|state| state.active);
        let level = if active == Some(true) {
            read_sdr(path.targetInfo).ok()
        } else {
            None
        };
        levels.push(TrayLevel {
            id,
            active,
            sdr: level,
        });
    }
    Ok(levels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_sdr_range_round_trips_and_clamps() {
        for percent in 0..=100 {
            assert_eq!(sdr_percent(white_level(percent)), percent);
        }
        assert_eq!(white_level(0), 1000);
        assert_eq!(white_level(100), 6000);
        assert_eq!(sdr_percent(3000), 40);
        assert_eq!(sdr_percent(u32::MAX), 100);
        assert_eq!(sdr_percent(100), 0);
    }

    #[test]
    #[ignore = "temporarily enables HDR and adjusts SDR brightness on one physical display"]
    fn tray_hdr_round_trip() -> Result<()> {
        ensure!(
            std::env::var("DISPLAYRIG_TEST_HDR").as_deref() == Ok("1"),
            "Set DISPLAYRIG_TEST_HDR=1 to exercise physical controls."
        );
        let monitor = tray_levels()?
            .into_iter()
            .find(|level| level.active == Some(false))
            .context("Requires an HDR-capable monitor with HDR off")?;
        let id = &monitor.id;
        let original = read(active_target(id)?).context("Cannot read HDR preference")?;
        ensure!(!original.preference, "HDR preference already enabled");
        let mut saved = None;
        let exercise = (|| -> Result<()> {
            crate::displays::set_hdr(id, true)?;
            std::thread::sleep(std::time::Duration::from_millis(800));
            let raw = read_white_level(active_target(id)?)?;
            ensure!((1000..=6000).contains(&raw), "Unexpected white level {raw}");
            saved = Some(raw);
            let level = sdr_percent(raw);
            let next = if level < 100 { level + 1 } else { level - 1 };
            sdr_brightness(id, Some(next))?;
            std::thread::sleep(std::time::Duration::from_millis(250));
            let actual = sdr_brightness(id, None)?;
            println!("SDR brightness {level}% -> {actual}%");
            ensure!(actual == next, "Expected {next}%");
            Ok(())
        })();
        let restore_level = (|| -> Result<()> {
            if let Some(raw) = saved {
                let target = active_target(id)?;
                write_white_level(target, raw)?;
                std::thread::sleep(std::time::Duration::from_millis(250));
                ensure!(
                    read_white_level(target)? == raw,
                    "SDR white level differed after restore"
                );
            }
            Ok(())
        })();
        crate::displays::set_hdr(id, false)?;
        ensure!(
            !read(active_target(id)?)
                .context("Cannot verify HDR")?
                .preference,
            "HDR preference differed after restore"
        );
        restore_level?;
        exercise
    }

    #[test]
    #[ignore = "requires a Windows desktop with an active HDR-capable display"]
    fn read_active_hdr() {
        let layout = crate::displays::current_layout().unwrap();
        let states: Vec<_> = layout
            .values()
            .map(|settings| settings.hdr_enabled)
            .collect();
        println!("Active display HDR states: {states:?}");
        assert!(states.iter().any(Option::is_some));
    }

    #[test]
    fn distinguishes_active_hdr_from_wide_color_and_user_preference() {
        let mut info = ColorInfo {
            flags: 3,
            active_mode: 1,
            ..Default::default()
        };
        assert!(info.state().is_none());
        info.flags |= HDR_SUPPORTED | HDR_USER_ENABLED;
        let state = info.state().unwrap();
        assert!(!state.active);
        assert!(state.preference);
        info.active_mode = MODE_HDR;
        assert!(info.state().unwrap().active);
    }
}
