pub(crate) use crate::controls::scroll_viewer::scroll_host;

/// Available height for the scroll hosts, based on NavigationView::UpdatePaneLayout.
pub(crate) fn partition(available: f32, menu: f32, footer: f32) -> (f32, f32, bool) {
    let available = available.max(0.);
    if menu == 0. {
        return (0., available, false);
    }
    if footer == 0. {
        return (available, 0., false);
    }
    if menu + footer <= available {
        return (available - footer, footer, false);
    }
    let half = available / 2.;
    if menu <= half {
        (menu, available - menu, true)
    } else if footer <= half {
        (available - footer, footer, true)
    } else {
        (half, half, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_groups_keep_their_height_before_overflow_is_shared() {
        assert_eq!(partition(240., 40., 80.), (160., 80., false));
        assert_eq!(partition(240., 280., 80.), (160., 80., true));
        assert_eq!(partition(240., 80., 280.), (80., 160., true));
        assert_eq!(partition(240., 280., 280.), (120., 120., true));
        assert_eq!(partition(240., 0., 280.), (0., 240., false));
    }
}
