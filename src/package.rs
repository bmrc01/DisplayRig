//! Windows package identity and per-user state for the MSIX build.
use std::path::PathBuf;
use windows::Foundation::{Collections::IPropertySet, IPropertyValue, PropertyValue};
use windows::Storage::ApplicationData;
use windows::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER, Storage::Packaging::Appx::GetCurrentPackageFullName,
};
use windows::core::{HSTRING, Interface, Result};

const WELCOME_SEEN: &str = "welcome_seen";
const ANALYTICS_REVOKED: &str = "analytics_revoked";

pub(crate) fn is_packaged() -> bool {
    let mut length = 0;
    // SAFETY: The length is writable; a null buffer requests the required length.
    unsafe { GetCurrentPackageFullName(&mut length, None) == ERROR_INSUFFICIENT_BUFFER }
}

pub(crate) fn local_folder() -> Result<PathBuf> {
    let path = ApplicationData::Current()?.LocalFolder()?.Path()?;
    Ok(PathBuf::from(path.to_os_string()))
}

fn local_settings() -> Result<IPropertySet> {
    ApplicationData::Current()?.LocalSettings()?.Values()
}

pub(crate) fn welcome_seen() -> Result<bool> {
    let settings = local_settings()?;
    let key = HSTRING::from(WELCOME_SEEN);
    if !settings.HasKey(&key)? {
        return Ok(false);
    }
    settings
        .Lookup(&key)?
        .cast::<IPropertyValue>()?
        .GetBoolean()
}

pub(crate) fn mark_welcome_seen() -> Result<()> {
    local_settings()?.Insert(
        &HSTRING::from(WELCOME_SEEN),
        &PropertyValue::CreateBoolean(true)?,
    )?;
    Ok(())
}

pub(crate) fn analytics_revoked() -> Result<bool> {
    let settings = local_settings()?;
    let key = HSTRING::from(ANALYTICS_REVOKED);
    if !settings.HasKey(&key)? {
        return Ok(false);
    }
    settings
        .Lookup(&key)?
        .cast::<IPropertyValue>()?
        .GetBoolean()
}

pub(crate) fn set_analytics_revoked(revoked: bool) -> Result<()> {
    local_settings()?.Insert(
        &HSTRING::from(ANALYTICS_REVOKED),
        &PropertyValue::CreateBoolean(revoked)?,
    )?;
    Ok(())
}
