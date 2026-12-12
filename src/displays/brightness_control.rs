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

use crate::profiles::DesktopMode;

#[derive(Debug)]
pub(crate) struct BrightnessControl(Backend);

#[derive(Debug)]
enum Backend {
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
    if path.targetInfo.outputTechnology == DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL {
        return None;
    }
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
        .ok()?;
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
    if !unsafe { GetMonitorInfoW(monitor, std::ptr::from_mut(&mut info).cast()) }.as_bool()
        || info.szDevice != name.viewGdiDeviceName
    {
        return None;
    }
    let mut device = DISPLAY_DEVICEW {
        cb: size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: Windows supplied the NUL-terminated source name and the output buffer is writable.
    if !unsafe {
        EnumDisplayDevicesW(
            PCWSTR(info.szDevice.as_ptr()),
            0,
            &mut device,
            EDD_GET_DEVICE_INTERFACE_NAME,
        )
    }
    .as_bool()
        || !super::utf16(&device.DeviceID).eq_ignore_ascii_case(id)
    {
        return None;
    }
    let mut count = 0;
    let mut physical = [PHYSICAL_MONITOR::default()];
    // SAFETY: There must be exactly one physical monitor for this verified source.
    unsafe {
        GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).ok()?;
        if count != 1 {
            return None;
        }
        GetPhysicalMonitorsFromHMONITOR(monitor, &mut physical).ok()?;
    }
    let monitor = PhysicalMonitor(physical[0].hPhysicalMonitor);
    Some(monitor)
}

#[derive(Debug)]
pub(crate) struct PowerControl(PhysicalMonitor);

impl PowerControl {
    pub(super) fn discover(
        path: &DISPLAYCONFIG_PATH_INFO,
        mode: DesktopMode,
        id: &str,
    ) -> Option<Self> {
        let monitor = physical_monitor(path, mode, id)?;
        let mut length = 0;
        // SAFETY: handle is live and length points to writable storage.
        if !BOOL(unsafe { GetCapabilitiesStringLength(monitor.0, &mut length) }).as_bool()
            || !(1..=65536).contains(&length)
        {
            return None;
        }
        let mut bytes = vec![0u8; length as usize];
        // SAFETY: buffer has the size reported by Windows.
        if !BOOL(unsafe { CapabilitiesRequestAndCapabilitiesReply(monitor.0, &mut bytes) })
            .as_bool()
            || !supports_power_off(&bytes)
        {
            return None;
        }
        let (mut current, mut maximum) = (0, 0);
        // SAFETY: handle is live and output pointers are writable.
        if !BOOL(unsafe {
            GetVCPFeatureAndVCPFeatureReply(monitor.0, 0xd6, None, &mut current, Some(&mut maximum))
        })
        .as_bool()
            || current != 1
        {
            return None;
        }
        Some(Self(monitor))
    }
    pub(crate) fn off(&self) -> Result<()> {
        // D6=05 is MCCS power-button equivalent, not DPMS off (04).
        // SAFETY: handle was verified for this target and 05 was advertised.
        BOOL(unsafe { SetVCPFeature(self.0.0, 0xd6, 5) })
            .ok()
            .context("Monitor rejected power off")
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
