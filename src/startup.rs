use std::ffi::OsString;
use std::io::{self, ErrorKind};
use std::os::windows::ffi::OsStrExt;

use anyhow::{Result, bail, ensure};
use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::core::HSTRING;
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE};

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE_NAME: &str = "DisplayRig";
const TASK_ID: &str = "DisplayRigStartup";

/// Always trust the state Windows reports, including a user's explicit decision
/// to block startup in Settings or Task Manager.
pub(crate) async fn update(desired: Option<bool>) -> Result<bool> {
    if !crate::package::is_packaged() {
        if let Some(enabled) = desired {
            set_unpacked_enabled(enabled)?;
        }
        return unpacked_enabled();
    }

    let task = StartupTask::GetAsync(&HSTRING::from(TASK_ID))?.await?;
    let state = task.State()?;
    match desired {
        Some(true) if state == StartupTaskState::Disabled => {
            let state = task.RequestEnableAsync()?.await?;
            ensure!(startup_state_enabled(state), "{}", enable_failure(state));
            Ok(true)
        }
        Some(true) if !startup_state_enabled(state) => bail!("{}", enable_failure(state)),
        Some(false) if state == StartupTaskState::EnabledByPolicy => {
            bail!("Windows policy requires DisplayRig to start at sign-in.")
        }
        Some(false) if state == StartupTaskState::Enabled => {
            task.Disable()?;
            Ok(startup_state_enabled(task.State()?))
        }
        _ => Ok(startup_state_enabled(state)),
    }
}

fn startup_state_enabled(state: StartupTaskState) -> bool {
    matches!(
        state,
        StartupTaskState::Enabled | StartupTaskState::EnabledByPolicy
    )
}

fn enable_failure(state: StartupTaskState) -> &'static str {
    match state {
        StartupTaskState::DisabledByUser => {
            "Enable DisplayRig in Windows Settings > Apps > Startup."
        }
        StartupTaskState::DisabledByPolicy => {
            "Windows policy prevents DisplayRig from starting at sign-in."
        }
        _ => "Windows did not enable startup for DisplayRig.",
    }
}

fn command() -> io::Result<OsString> {
    // Velopack keeps the executable at the same path under `current` across updates.
    let mut command = OsString::from("\"");
    command.push(std::env::current_exe()?);
    command.push("\"");
    Ok(command)
}

fn missing_as_none<T>(result: io::Result<T>) -> io::Result<Option<T>> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn unpacked_enabled() -> Result<bool> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let Some(key) = missing_as_none(user.open_subkey_with_flags(RUN_KEY, KEY_QUERY_VALUE))? else {
        return Ok(false);
    };
    Ok(missing_as_none(key.get_value::<OsString, _>(VALUE_NAME))? == Some(command()?))
}

pub(crate) fn set_unpacked_enabled(enabled: bool) -> Result<()> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    if enabled {
        let command = command()?;
        ensure!(
            command.encode_wide().count() <= 260,
            "The DisplayRig executable path is too long for Windows startup."
        );
        let (key, _) = user.create_subkey_with_flags(RUN_KEY, KEY_SET_VALUE)?;
        key.set_value(VALUE_NAME, &command)?;
    } else if let Some(key) =
        missing_as_none(user.open_subkey_with_flags(RUN_KEY, KEY_QUERY_VALUE | KEY_SET_VALUE))?
        && missing_as_none(key.get_value::<OsString, _>(VALUE_NAME))? == Some(command()?)
    {
        missing_as_none(key.delete_value(VALUE_NAME))?;
    }
    Ok(())
}
