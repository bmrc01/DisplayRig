#![cfg(windows)]

use std::{fs, path::PathBuf};

use velopack::{UpdateCheck, UpdateManager, locator::VelopackLocatorConfig, sources::FileSource};

/// Checks a real Velopack feed and package without installing or starting anything.
#[test]
#[ignore = "set DISPLAYRIG_VELOPACK_FEED_DIR to a local releases.win.json and full nupkg"]
fn published_package_downloads_and_can_be_read_by_the_stable_sdk() {
    let feed = PathBuf::from(
        std::env::var_os("DISPLAYRIG_VELOPACK_FEED_DIR").expect("local Velopack feed directory"),
    );
    let temp = tempfile::tempdir().expect("isolated installation fixture");
    let root = temp.path();
    let current = root.join("current");
    let packages = root.join("packages");
    let updater = root.join("Update.exe");
    let manifest = current.join("sq.version");
    fs::create_dir(&current).unwrap();
    fs::create_dir(&packages).unwrap();
    fs::write(&updater, b"fixture updater, never executed").unwrap();
    fs::write(
        &manifest,
        "<package><metadata><id>DisplayRig.App</id><version>0.0.1</version>+         <mainExe>displayrig.exe</mainExe><channel>win</channel></metadata></package>",
    )
    .unwrap();
    let manager = UpdateManager::new(
        FileSource::new(&feed),
        None,
        Some(VelopackLocatorConfig {
            RootAppDir: root.to_path_buf(),
            UpdateExePath: updater.clone(),
            PackagesDir: packages.clone(),
            ManifestPath: manifest,
            CurrentBinaryDir: current,
            IsPortable: true,
        }),
    )
    .expect("load the isolated installation");

    let UpdateCheck::UpdateAvailable(update) =
        manager.check_for_updates().expect("read release feed")
    else {
        panic!("the fixture package should be newer than 0.0.1");
    };
    manager
        .download_updates(&update, None)
        .expect("verify and open the downloaded package");
    let info = update.TargetFullRelease;
    assert_eq!(info.PackageId, "DisplayRig.App");
    assert!(packages.join(&info.FileName).is_file());
    assert!(fs::read(updater).unwrap().starts_with(b"MZ"));
    let pending = manager
        .get_update_pending_restart()
        .expect("read the downloaded nupkg manifest");
    assert_eq!(pending.Version, info.Version);
    println!(
        "Checked package version {}; no update was applied",
        info.Version
    );
}
