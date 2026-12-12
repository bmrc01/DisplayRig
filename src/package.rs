//! Windows package identity and per-user state for the MSIX build.
use windows::Foundation::{Collections::IPropertySet, IPropertyValue, PropertyValue};
use windows::Storage::ApplicationData;
use windows::Win32::{
    Foundation::ERROR_INSUFFICIENT_BUFFER, Storage::Packaging::Appx::GetCurrentPackageFullName,
};
use windows::core::{HSTRING, Interface, Result};

const WELCOME_SEEN: &str = "welcome_seen";

pub(crate) fn is_packaged() -> bool {
    let mut length = 0;
    // SAFETY: The length is writable; a null buffer requests the required length.
    unsafe { GetCurrentPackageFullName(&mut length, None) == ERROR_INSUFFICIENT_BUFFER }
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
