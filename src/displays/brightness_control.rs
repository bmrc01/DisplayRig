use anyhow::{Context, Result, ensure};
use brightness::blocking::{Brightness, BrightnessDevice};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::{HANDLE, POINT};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFOEXW,
    MonitorFromPoint,
};
use windows::Win32::UI::WindowsAndMessaging::EDD_GET_DEVICE_INTERFACE_NAME;
use windows::core::{BOOL, PCWSTR};

use super::PowerIdentity;
use crate::profiles::DesktopMode;

#[derive(Debug)]
pub(crate) struct BrightnessControl(Backend);

#[derive(Debug)]
enum Backend {
    #[cfg(test)]
    Fixture(std::sync::Mutex<Vec<u32>>),
    External {
        monitor: PhysicalMonitor,
        min: u32,
        max: u32,
    },
    Compatible(BrightnessDevice),
}

#[derive(Debug)]
struct PhysicalMonitor(HANDLE);

// Windows monitor handles are process-wide. The app serializes I/O for each monitor.
unsafe impl Send for PhysicalMonitor {}
unsafe impl Sync for PhysicalMonitor {}

impl Drop for PhysicalMonitor {
    fn drop(&mut self) {
        // SAFETY: This is the uniquely owned handle returned by the enumeration call.
        let _ = unsafe { DestroyPhysicalMonitor(self.0) };
    }
}

impl PhysicalMonitor {
    fn read(&self) -> Result<(u32, u32, u32)> {
        let (mut min, mut current, mut max) = (0, 0, 0);
        // SAFETY: The monitor handle is live and the output pointers are writable.
        BOOL(unsafe { GetMonitorBrightness(self.0, &mut min, &mut current, &mut max) })
            .ok()
            .context("Could not read monitor brightness")?;
        ensure!(
            min < max && (min..=max).contains(&current),
            "Invalid monitor brightness range."
        );
        Ok((min, current, max))
    }
}

impl BrightnessControl {
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self(Backend::Fixture(Default::default()))
    }

    #[cfg(test)]
    pub(crate) fn writes(&self) -> Vec<u32> {
        let Backend::Fixture(levels) = &self.0 else {
            panic!("expected fixture")
        };
        levels.lock().unwrap().clone()
    }

    pub(super) fn compatible(device: BrightnessDevice) -> Result<(Self, u32)> {
        let control = Self(Backend::Compatible(device));
        let level = control.read()?;
        Ok((control, level))
    }

    pub(super) fn external(
        path: &DISPLAYCONFIG_PATH_INFO,
        mode: DesktopMode,
        id: &str,
    ) -> Option<(Self, u32)> {
        let monitor = physical_monitor(path, mode, id)?;
        let (min, current, max) = monitor.read().ok()?;
        Some((
            Self(Backend::External { monitor, min, max }),
            percentage(min, current, max),
        ))
    }

    pub(crate) fn write(&self, level: u32) -> Result<u32> {
        debug_assert!(level <= 100);
        match &self.0 {
            #[cfg(test)]
            Backend::Fixture(levels) => {
                std::thread::sleep(std::time::Duration::from_millis(20));
                let mut levels = levels.lock().unwrap();
                levels.push(level);
                ensure!(level != 13, "simulated write failure");
                Ok(level)
            }
            Backend::External { monitor, min, max } => {
                // The range is cached from enumeration, so this sends only the write.
                let raw = min + ((u64::from(max - min) * u64::from(level) + 50) / 100) as u32;
                // SAFETY: The monitor handle is live and the value is in the reported range.
                BOOL(unsafe { SetMonitorBrightness(monitor.0, raw) })
                    .ok()
                    .context("Could not set monitor brightness")?;
                Ok(percentage(*min, raw, *max))
            }
            Backend::Compatible(device) => {
                device.set(level).context("Could not set brightness")?;
                Ok(level)
            }
        }
    }

    pub(crate) fn read(&self) -> Result<u32> {
        let level = match &self.0 {
            #[cfg(test)]
            Backend::Fixture(levels) => {
                std::thread::sleep(std::time::Duration::from_millis(60));
                *levels.lock().unwrap().last().unwrap()
            }
            Backend::External { monitor, .. } => {
                let (min, current, max) = monitor.read()?;
                percentage(min, current, max)
            }
            Backend::Compatible(device) => device.get().context("Could not read brightness")?,
        };
        ensure!(level <= 100, "Invalid brightness value.");
        Ok(level)
    }
}

fn percentage(min: u32, raw: u32, max: u32) -> u32 {
    let range = u64::from(max - min);
    ((u64::from(raw - min) * 100 + range / 2) / range) as u32
}

fn physical_monitor(
    path: &DISPLAYCONFIG_PATH_INFO,
    mode: DesktopMode,
    id: &str,
) -> Option<PhysicalMonitor> {
    open_physical_monitor(path, mode, id).ok()
}

fn open_physical_monitor(
    path: &DISPLAYCONFIG_PATH_INFO,
    mode: DesktopMode,
    id: &str,
) -> Result<PhysicalMonitor> {
    ensure!(
        path.targetInfo.outputTechnology != DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL,
        "The display is an internal panel"
    );
    let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
            r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
            size: size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32,
            adapterId: path.sourceInfo.adapterId,
            id: path.sourceInfo.id,
        },
        ..Default::default()
    };
    // SAFETY: The header is first in the writable device-name packet.
    super::check(unsafe { DisplayConfigGetDeviceInfo(std::ptr::from_mut(&mut name).cast()) })
        .context("Windows could not resolve the active display source name")?;
    // SAFETY: The origin comes from the source's current desktop mode.
    let monitor = unsafe {
        MonitorFromPoint(
            POINT {
                x: mode.x,
                y: mode.y,
            },
            MONITOR_DEFAULTTONULL,
        )
    };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: cbSize tells Windows that the writable buffer is a MONITORINFOEXW.
    ensure!(
        unsafe { GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast()) }.as_bool(),
        "Windows could not find the screen at the active desktop coordinates"
    );
    ensure!(
        info.szDevice == name.viewGdiDeviceName,
        "The screen at the active desktop coordinates belongs to a different display source"
    );
    // A display source may retain inactive monitor interfaces ahead of the
    // active interface. Search the source by exact device ID, not by list slot.
    let mut matching_active = 0;
    let mut other_active = 0;
    for index in 0.. {
        let mut device = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: Windows supplied the NUL-terminated source name and device
        // is writable. The enumeration ends when there are no more entries.
        if !unsafe {
            EnumDisplayDevicesW(
                PCWSTR(info.szDevice.as_ptr()),
                index,
                &mut device,
                EDD_GET_DEVICE_INTERFACE_NAME,
            )
        }
        .as_bool()
        {
            break;
        }
        let matches = super::utf16(&device.DeviceID).eq_ignore_ascii_case(id);
        // DISPLAY_DEVICE_ACTIVE / ATTACHED_TO_DESKTOP is bit zero.
        let active = device.StateFlags.0 & 1 != 0;
        if active && matches {
            matching_active += 1;
        } else if active {
            other_active += 1;
        }
        #[cfg(test)]
        if std::env::var_os("DISPLAYRIG_TRACE_PHYSICAL_TARGET").is_some() {
            eprintln!("interface {index}: active={active}, exact match={matches}");
        }
    }
    ensure!(
        matching_active == 1 && other_active == 0,
        "The display source does not identify exactly one active interface matching the selected monitor"
    );
    let mut count = 0;
    let mut physical = [PHYSICAL_MONITOR::default()];
    // SAFETY: There must be exactly one physical monitor for this verified source.
    unsafe {
        GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count)
            .context("Windows could not count DDC/CI monitors on the selected screen")?;
        ensure!(
            count == 1,
            "Windows returned {count} DDC/CI monitors for the selected screen; expected exactly one"
        );
        GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical)
            .context("Windows could not open a DDC/CI handle for the selected monitor")?;
    }
    let monitor = PhysicalMonitor(physical[0].hPhysicalMonitor);
    Ok(monitor)
}

#[derive(Clone, Debug)]
pub(crate) struct PowerControl {
    _identity: PowerIdentity,
}

impl PowerControl {
    pub(super) fn new(identity: PowerIdentity) -> Self {
        Self {
            _identity: identity,
        }
    }

    pub(super) fn probe(
        path: &DISPLAYCONFIG_PATH_INFO,
        mode: DesktopMode,
        id: &str,
        may_continue: impl Fn() -> bool,
    ) -> Option<(bool, bool)> {
        if !may_continue() {
            return None;
        }
        let started = std::time::Instant::now();
        let Some(monitor) = physical_monitor(path, mode, id) else {
            ddc_timing(id, "open_verified_target", started.elapsed());
            return Some((false, false));
        };
        ddc_timing(id, "open_verified_target", started.elapsed());
        power_supported(&monitor, id, may_continue)
    }

    pub(super) fn read_on(
        path: &DISPLAYCONFIG_PATH_INFO,
        mode: DesktopMode,
        id: &str,
        may_continue: impl Fn() -> bool,
    ) -> Option<bool> {
        if !may_continue() {
            return None;
        }
        let started = std::time::Instant::now();
        let Some(monitor) = physical_monitor(path, mode, id) else {
            ddc_timing(id, "open_cached_target", started.elapsed());
            return Some(false);
        };
        ddc_timing(id, "open_cached_target", started.elapsed());
        read_power_on(&monitor, id, may_continue)
    }

    fn open_active(id: &str) -> Result<PhysicalMonitor> {
        // Re-resolve the exact Windows monitor device ID immediately before
        // writing, without relying on an advertised capability or cached state.
        let topology = super::enumerate(QDC_ALL_PATHS)
            .context("Could not revalidate the monitor before power off")?;
        let (display, paths) = topology
            .displays
            .get(&id.to_ascii_lowercase())
            .context("The monitor is no longer connected")?;
        ensure!(display.active, "The monitor is no longer active");
        let mut paths = paths
            .iter()
            .filter(|path| path.flags & super::PATH_ACTIVE != 0);
        let path = paths
            .next()
            .context("The monitor no longer has an active display path")?;
        ensure!(
            paths.next().is_none(),
            "The monitor has ambiguous active display paths"
        );
        ensure!(
            topology
                .active_paths
                .iter()
                .filter(|(source, target)| {
                    *source == super::source(path) && *target == super::target(path)
                })
                .count()
                == 1
                && topology
                    .active_paths
                    .iter()
                    .filter(|(source, _)| *source == super::source(path))
                    .count()
                    == 1,
            "The monitor no longer has a unique active display path"
        );
        let mode = display
            .settings
            .mode
            .context("The monitor no longer has an active desktop mode")?;
        open_physical_monitor(path, mode, &display.id)
            .context("Could not reopen the verified monitor")
    }

    pub(crate) fn off_active(id: &str) -> Result<()> {
        let started = std::time::Instant::now();
        let monitor = Self::open_active(id)?;
        ddc_timing(id, "action_reopen_verified_target", started.elapsed());
        // D6=05 is MCCS power-button equivalent, not DPMS off (04).
        // SAFETY: The fresh physical handle was mapped to this exact active target.
        BOOL(unsafe { SetVCPFeature(monitor.0, 0xd6, 5) })
            .ok()
            .context("Monitor rejected power off")
    }
}

fn power_supported(
    monitor: &PhysicalMonitor,
    id: &str,
    may_continue: impl Fn() -> bool,
) -> Option<(bool, bool)> {
    if !may_continue() {
        return None;
    }
    let started = std::time::Instant::now();
    let mut length = 0;
    // SAFETY: handle is live and length points to writable storage.
    let length_ok = BOOL(unsafe { GetCapabilitiesStringLength(monitor.0, &mut length) }).as_bool();
    ddc_timing(id, "capabilities_length", started.elapsed());
    if !may_continue() {
        return None;
    }
    if !length_ok || !(1..=65536).contains(&length) {
        return Some((false, false));
    }
    let started = std::time::Instant::now();
    let mut bytes = vec![0u8; length as usize];
    // SAFETY: buffer has the size reported by Windows.
    let capabilities_ok =
        BOOL(unsafe { CapabilitiesRequestAndCapabilitiesReply(monitor.0, &mut bytes) }).as_bool();
    ddc_timing(id, "capabilities_reply", started.elapsed());
    if !may_continue() {
        return None;
    }
    let advertised = capabilities_ok && supports_power_off(&bytes);
    if std::env::var_os("DISPLAYRIG_DDC_TIMING").is_some() {
        eprintln!("DDC {id} advertises_power_off: {advertised}");
    }
    if !advertised {
        return Some((false, false));
    }
    read_power_on(monitor, id, may_continue).map(|on| (true, on))
}

fn read_power_on(
    monitor: &PhysicalMonitor,
    id: &str,
    may_continue: impl Fn() -> bool,
) -> Option<bool> {
    if !may_continue() {
        return None;
    }
    let started = std::time::Instant::now();
    let (mut current, mut maximum) = (0, 0);
    // SAFETY: handle is live and output pointers are writable.
    let power_status_ok = BOOL(unsafe {
        GetVCPFeatureAndVCPFeatureReply(monitor.0, 0xd6, None, &mut current, Some(&mut maximum))
    })
    .as_bool();
    ddc_timing(id, "vcp_d6_read", started.elapsed());
    if !may_continue() {
        return None;
    }
    if std::env::var_os("DISPLAYRIG_DDC_TIMING").is_some() {
        eprintln!(
            "DDC {id} vcp_d6_state: query_ok={power_status_ok}, current={current}, max={maximum}"
        );
    }
    Some(power_status_ok && current == 1)
}

fn ddc_timing(id: &str, operation: &str, elapsed: std::time::Duration) {
    if std::env::var_os("DISPLAYRIG_DDC_TIMING").is_some() {
        eprintln!("DDC {id} {operation}: {elapsed:?}");
    }
}

// Parse only the vcp(...) section, and require an explicit D6( ... 05 ... ) list.
fn supports_power_off(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes).to_ascii_lowercase();
    let Some(start) = text.find("vcp(") else {
        return false;
    };
    let bytes = text.as_bytes();
    let mut i = start + 4;
    let mut depth = 1usize;
    while i < bytes.len() && depth > 0 {
        if depth == 1
            && i + 2 <= bytes.len()
            && &bytes[i..i + 2] == b"d6"
            && (i == start + 4 || bytes[i - 1].is_ascii_whitespace())
        {
            i += 2;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if bytes.get(i) != Some(&b'(') {
                return false;
            }
            i += 1;
            let begin = i;
            while i < bytes.len() && bytes[i] != b')' && bytes[i] != b'(' {
                i += 1;
            }
            return bytes.get(i) == Some(&b')')
                && text[begin..i].split_ascii_whitespace().any(|v| v == "05");
        }
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        i += 1;
    }
    false
}

#[cfg(test)]
mod power_tests {
    use super::supports_power_off;
    #[test]
    fn requires_explicit_power_off_in_vcp_list() {
        assert!(supports_power_off(
            b"(prot(monitor)vcp(10 14(05) D6(01 04 05) DF))"
        ));
        for value in [
            "vcp(D6(01 04))",
            "vcp(D6)",
            "vcp(10(05)) D6(05)",
            "vcp(D6(01 050))",
            "vcp(D6(05",
        ] {
            assert!(!supports_power_off(value.as_bytes()), "{value}");
        }
    }
}

#[cfg(test)]
#[test]
#[ignore = "desktop diagnostic: opens monitor handles without reading or writing VCP"]
fn diagnose_power_target_read_only() {
    let topology = super::enumerate(QDC_ALL_PATHS).expect("enumerate current Windows displays");
    for (display, _) in topology.displays.values().filter(|(d, _)| d.active) {
        match PowerControl::open_active(&display.id) {
            Ok(_) => println!("{}: verified physical DDC/CI handle opened", display.name),
            Err(error) => println!("{}: {error:#}", display.name),
        }
    }
}
