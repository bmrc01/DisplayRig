use super::*;

/// Read-only monitor benchmark. Explicitly opt in on a Windows desktop.
#[test]
#[ignore = "requires attached physical monitors; uses read-only DDC/CI"]
fn scan_read_only() {
    let count = std::env::var("DISPLAYRIG_SCAN_SAMPLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(7);
    for sample in 0..count {
        let started = std::time::Instant::now();
        let previews = std::cell::RefCell::new(Vec::new());
        let s = scan_with_preview(
            || true,
            |snapshot| {
                let available = snapshot
                    .displays
                    .iter()
                    .filter(|d| d.active)
                    .map(|d| (d.id.clone(), d.brightness))
                    .collect::<Vec<_>>();
                let supported = snapshot
                    .displays
                    .iter()
                    .filter(|d| d.active && d.power_control.is_some() && d.power_on)
                    .count();
                previews.borrow_mut().push((
                    started.elapsed(),
                    available,
                    snapshot.power_complete,
                    supported,
                ));
            },
        )
        .unwrap();
        let elapsed = started.elapsed();
        let active: Vec<_> = s
            .displays
            .iter()
            .filter(|d| d.active)
            .map(|d| {
                (
                    d.name.as_str(),
                    d.brightness,
                    d.power_control.is_some(),
                    d.power_on,
                )
            })
            .collect();
        let previews = previews.into_inner();
        let (first, available, _, _) = previews.first().expect("topology and brightness published");
        assert_eq!(
            *available,
            s.displays
                .iter()
                .filter(|d| d.active)
                .map(|d| (d.id.clone(), d.brightness))
                .collect::<Vec<_>>()
        );
        let start = std::time::Instant::now();
        let main = scan().unwrap();
        let main_ready = start.elapsed();
        assert_eq!(
            *available,
            main.displays
                .iter()
                .filter(|d| d.active)
                .map(|d| (d.id.clone(), d.brightness))
                .collect::<Vec<_>>()
        );
        assert!(main.displays.iter().all(|d| d.power_control.is_none()));
        let power_start = std::time::Instant::now();
        let power_only = scan_power_with_preview(|| true, |_| {}).unwrap();
        let power_only_ready = power_start.elapsed();
        assert!(power_only.power_complete);
        assert!(
            power_only
                .displays
                .iter()
                .all(|display| display.brightness.is_none())
        );
        assert_eq!(
            s.displays
                .iter()
                .filter(|display| display.active)
                .map(|display| {
                    (
                        &display.id,
                        display.power_control.is_some(),
                        display.power_on,
                    )
                })
                .collect::<Vec<_>>(),
            power_only
                .displays
                .iter()
                .filter(|display| display.active)
                .map(|display| {
                    (
                        &display.id,
                        display.power_control.is_some(),
                        display.power_on,
                    )
                })
                .collect::<Vec<_>>()
        );
        let first_eligible = previews
            .iter()
            .find(|(_, _, _, supported)| *supported > 0)
            .map(|(elapsed, _, _, _)| *elapsed);
        let fully_eligible = previews
            .iter()
            .find(|(_, _, complete, _)| *complete)
            .map(|(elapsed, _, _, _)| *elapsed);
        println!(
            "sample {} ({}): main/brightness {:?}; tray first brightness {:?}; first eligible monitor-off {:?}; all power checks {:?}; tray total {:?}; cached power-only refresh {:?}; {:?}",
            sample + 1,
            if sample == 0 { "cold" } else { "warm" },
            main_ready,
            first,
            first_eligible,
            fully_eligible,
            elapsed,
            power_only_ready,
            active
        );
    }
}
