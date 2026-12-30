//! Contextual `TeachingTip` onboarding, 3-step Quick Guide tour, and anchored `Flyout` overlays.
use crate::app::theme::{ButtonStyle, ICON_BRIGHTNESS, ICON_PROFILES, Theme, icon};
use crate::app::{DisplayPanel, Page};
use fluent_gpui::{CheckBox, CheckState, Flyout, FlyoutAnchor, FlyoutPlacementMode, TeachingTip};
use gpui::{Context, FontWeight, SharedString, Window, div, point, prelude::*, px};
use std::cell::RefCell;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum TourStep {
    Brightness,
    Profiles,
    Shortcuts,
}

impl TourStep {
    fn index(self) -> usize {
        match self {
            Self::Brightness => 1,
            Self::Profiles => 2,
            Self::Shortcuts => 3,
        }
    }

    fn page(self) -> Page {
        match self {
            Self::Brightness | Self::Profiles => Page::Home,
            Self::Shortcuts => Page::Shortcuts,
        }
    }

    fn next(self) -> Option<Self> {
        match self {
            Self::Brightness => Some(Self::Profiles),
            Self::Profiles => Some(Self::Shortcuts),
            Self::Shortcuts => None,
        }
    }

    fn prev(self) -> Option<Self> {
        match self {
            Self::Brightness => None,
            Self::Profiles => Some(Self::Brightness),
            Self::Shortcuts => Some(Self::Profiles),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(in crate::app) enum ActiveTip {
    /// Shown once after the user saves their very first profile.
    FirstProfile { profile_name: String },
    /// Shown once on the user's first visit to Shortcuts.
    Shortcuts,
    /// Manually launched 3-step tour from Settings -> Quick guide.
    Tour(TourStep),
}

#[derive(Default)]
pub(in crate::app) struct QuickGuide {
    pub(in crate::app) active: Option<ActiveTip>,
    /// Set during programmatic tour page switches so `navigate` doesn't cancel the tour.
    navigating_tour: bool,
}

impl QuickGuide {
    pub(in crate::app) fn is_tour(&self) -> bool {
        matches!(self.active, Some(ActiveTip::Tour(_)))
    }
}

/// Stable anchor registry for `Flyout` and `TeachingTip` targets inside the main window.
#[derive(Default)]
pub(in crate::app) struct UiAnchors {
    pub(in crate::app) brightness_section: FlyoutAnchor,
    pub(in crate::app) profiles_section: FlyoutAnchor,
    pub(in crate::app) shortcuts_section: FlyoutAnchor,
    pub(in crate::app) shortcuts_primary: FlyoutAnchor,
    power_buttons: RefCell<BTreeMap<String, FlyoutAnchor>>,
    sdr_help_buttons: RefCell<BTreeMap<String, FlyoutAnchor>>,
    profile_cards: RefCell<BTreeMap<String, FlyoutAnchor>>,
}

impl UiAnchors {
    pub(in crate::app) fn power_button(&self, display_id: &str) -> FlyoutAnchor {
        self.power_buttons
            .borrow_mut()
            .entry(display_id.to_owned())
            .or_default()
            .clone()
    }

    pub(in crate::app) fn sdr_help_button(&self, display_id: &str) -> FlyoutAnchor {
        self.sdr_help_buttons
            .borrow_mut()
            .entry(display_id.to_owned())
            .or_default()
            .clone()
    }

    pub(in crate::app) fn profile_card(&self, name: &str) -> FlyoutAnchor {
        self.profile_cards
            .borrow_mut()
            .entry(name.to_owned())
            .or_default()
            .clone()
    }

    /// Clear measured bounds whenever navigating pages or closing the main window
    /// so no overlay can ever attach to stale geometry from another view.
    pub(in crate::app) fn clear_all(&self) {
        self.brightness_section.clear();
        self.profiles_section.clear();
        self.shortcuts_section.clear();
        self.shortcuts_primary.clear();
        for anchor in self.power_buttons.borrow().values() {
            anchor.clear();
        }
        for anchor in self.sdr_help_buttons.borrow().values() {
            anchor.clear();
        }
        for anchor in self.profile_cards.borrow().values() {
            anchor.clear();
        }
    }
}

impl DisplayPanel {
    pub(in crate::app) fn dismiss_transient_overlays(&mut self) {
        self.home_power_confirm = None;
        self.sdr_help_display = None;
        self.quick_guide.active = None;
    }

    /// Dismiss the highest-priority non-modal overlay on Escape.
    /// Returns true if an overlay was dismissed.
    pub(in crate::app) fn dismiss_overlay_on_escape(&mut self) -> bool {
        if self.home_power_confirm.take().is_some() {
            return true;
        }
        if self.sdr_help_display.take().is_some() {
            return true;
        }
        if self.quick_guide.active.take().is_some() {
            return true;
        }
        false
    }

    pub(in crate::app) fn show_first_profile_tip(
        &mut self,
        profile_name: String,
        cx: &mut Context<Self>,
    ) {
        if self.preview_mock
            || self.app_settings.seen_profile_tip
            || self.quick_guide.is_tour()
            || self.page != Page::Home
            || self.editor.is_some()
        {
            return;
        }
        self.home_power_confirm = None;
        self.sdr_help_display = None;
        self.quick_guide.active = Some(ActiveTip::FirstProfile { profile_name });
        self.update_app_settings(|s| s.seen_profile_tip = true, cx);
    }

    pub(in crate::app) fn maybe_show_shortcuts_tip(&mut self, cx: &mut Context<Self>) {
        if self.preview_mock
            || self.app_settings.seen_shortcuts_tip
            || self.quick_guide.is_tour()
            || self.page != Page::Shortcuts
        {
            return;
        }
        self.quick_guide.active = Some(ActiveTip::Shortcuts);
        self.update_app_settings(|s| s.seen_shortcuts_tip = true, cx);
    }

    pub(in crate::app) fn handle_navigation_overlays(
        &mut self,
        page: Page,
        cx: &mut Context<Self>,
    ) {
        self.home_power_confirm = None;
        self.sdr_help_display = None;
        self.anchors.clear_all();
        if !self.quick_guide.navigating_tour {
            self.quick_guide.active = None;
            if page == Page::Shortcuts {
                self.maybe_show_shortcuts_tip(cx);
            }
        }
    }

    pub(in crate::app) fn maybe_start_onboarding_tour(&mut self, cx: &mut Context<Self>) {
        if self.preview_mock || self.app_settings.seen_welcome_tour || self.editor.is_some() {
            return;
        }
        self.update_app_settings(|s| s.seen_welcome_tour = true, cx);
        self.go_to_tour_step(TourStep::Brightness, cx);
    }

    pub(super) fn show_quick_guide(&mut self, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        self.go_to_tour_step(TourStep::Brightness, cx);
    }

    fn go_to_tour_step(&mut self, step: TourStep, cx: &mut Context<Self>) {
        if self.editor.is_some() {
            return;
        }
        self.home_power_confirm = None;
        self.sdr_help_display = None;
        let target_page = step.page();
        if self.page != target_page {
            self.quick_guide.navigating_tour = true;
            self.navigate(target_page, cx);
            self.quick_guide.navigating_tour = false;
        }
        match step {
            TourStep::Brightness => {
                self.home_scroll.scroll.set_offset(point(px(0.), px(0.)));
            }
            TourStep::Profiles => {
                // Scroll down slightly only if the profiles section is below the fold.
                if let Some(bounds) = self.anchors.profiles_section.last_bounds() {
                    let y = f32::from(bounds.origin.y);
                    if y > 420. {
                        let current = f32::from(self.home_scroll.scroll.offset().y);
                        self.home_scroll
                            .scroll
                            .set_offset(point(px(0.), px((current - (y - 160.)).min(0.))));
                    }
                }
            }
            TourStep::Shortcuts => {
                self.shortcuts_scroll
                    .scroll
                    .set_offset(point(px(0.), px(0.)));
            }
        }
        self.quick_guide.active = Some(ActiveTip::Tour(step));
        // Reaching the equivalent tour steps prevents immediately re-showing auto tips.
        match step {
            TourStep::Brightness => {}
            TourStep::Profiles => {
                if !self.app_settings.seen_profile_tip {
                    self.update_app_settings(|s| s.seen_profile_tip = true, cx);
                }
            }
            TourStep::Shortcuts => {
                if !self.app_settings.seen_shortcuts_tip {
                    self.update_app_settings(|s| s.seen_shortcuts_tip = true, cx);
                }
            }
        }
        cx.notify();
    }

    pub(in crate::app) fn home_power_confirm_flyout(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Flyout> {
        if self.page != Page::Home || self.editor.is_some() {
            return None;
        }
        let confirm = self.home_power_confirm.as_ref()?;
        let id = confirm.target.ids.first()?;
        let anchor = self.anchors.power_button(id);
        let name = confirm
            .target
            .display_name
            .as_deref()
            .unwrap_or_default()
            .to_owned();
        let owner_check = cx.entity().downgrade();
        let owner_cancel = cx.entity().downgrade();
        let owner_confirm = cx.entity().downgrade();
        let owner_dismiss = cx.entity().downgrade();
        let target = confirm.target.clone();
        let dont_ask = confirm.dont_ask_again;
        let checked = if dont_ask {
            CheckState::Checked
        } else {
            CheckState::Unchecked
        };
        let content = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("power_confirm_single_title", name = name)),
            )
            .child(
                div()
                    .text_color(theme.secondary)
                    .child(tr!("power_warning")),
            )
            .child(
                CheckBox::new("home-power-dont-ask", tr!("dont_ask_again"))
                    .state(checked)
                    .light_theme(theme.light)
                    .with_accent(theme.accent)
                    .on_state_changed(move |state, _, cx| {
                        let _ = owner_check.update(cx, |panel, cx| {
                            if let Some(confirm) = panel.home_power_confirm.as_mut() {
                                confirm.dont_ask_again = state == CheckState::Checked;
                                cx.notify();
                            }
                        });
                    }),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        theme
                            .button(
                                "home-power-cancel",
                                tr!("cancel"),
                                true,
                                move |_, window, cx| {
                                    let _ = owner_cancel.update(cx, |panel, cx| {
                                        if let Some(confirm) = panel.home_power_confirm.take()
                                            && let Some(prev) = confirm.return_focus
                                        {
                                            prev.focus(window, cx);
                                        }
                                        cx.notify();
                                    });
                                },
                            )
                            .focus(&confirm.cancel_focus),
                    )
                    .child(
                        theme
                            .styled_button(
                                "home-power-confirm",
                                ButtonStyle::Accent,
                                self.power_ready(),
                                move |_, _, cx| {
                                    let _ = owner_confirm.update(cx, |panel, cx| {
                                        let dont_ask = panel
                                            .home_power_confirm
                                            .take()
                                            .is_some_and(|c| c.dont_ask_again);
                                        panel.confirm_power_off(target.clone(), dont_ask, cx);
                                        cx.notify();
                                    });
                                },
                            )
                            .label(tr!("turn_off_action")),
                    ),
            );
        Some(
            Flyout::new(
                SharedString::from(format!("home-power-flyout-{id}")),
                content,
            )
            .anchor(&anchor)
            .placement(FlyoutPlacementMode::BottomEdgeAlignedRight)
            .open(true)
            .light_dismiss(true)
            .light_theme(theme.light)
            .max_width(px(300.))
            .initial_focus(&confirm.cancel_focus)
            .aria_label(tr!("power_confirm_single_title", name = name))
            .on_dismiss(move |_, _, cx| {
                let _ = owner_dismiss.update(cx, |panel, cx| {
                    panel.home_power_confirm = None;
                    cx.notify();
                });
            }),
        )
    }

    pub(in crate::app) fn sdr_help_flyout(
        &self,
        theme: Theme,
        cx: &Context<Self>,
    ) -> Option<Flyout> {
        if self.page != Page::Home || self.editor.is_some() {
            return None;
        }
        let id = self.sdr_help_display.as_ref()?;
        let anchor = self.anchors.sdr_help_button(id);
        let owner = cx.entity().downgrade();
        let content = div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr!("sdr_help_title")),
            )
            .child(
                div()
                    .text_color(theme.secondary)
                    .child(tr!("sdr_help_body")),
            );
        Some(
            Flyout::new(SharedString::from(format!("sdr-help-flyout-{id}")), content)
                .anchor(&anchor)
                .placement(FlyoutPlacementMode::BottomEdgeAlignedLeft)
                .open(true)
                .light_dismiss(true)
                .light_theme(theme.light)
                .max_width(px(300.))
                .aria_label(tr!("sdr_help_title"))
                .on_dismiss(move |_, _, cx| {
                    let _ = owner.update(cx, |panel, cx| {
                        panel.sdr_help_display = None;
                        cx.notify();
                    });
                }),
        )
    }

    pub(in crate::app) fn active_teaching_tip(
        &self,
        theme: Theme,
        window: &Window,
        cx: &Context<Self>,
    ) -> Option<TeachingTip> {
        // Suppress TeachingTip while any modal dialog or interactive Flyout is open.
        if self.shortcut_capture.is_some()
            || self.profile_name.is_some()
            || self.delete_profile.is_some()
            || self.discard_editor.is_some()
            || self.home_power_confirm.is_some()
            || self.sdr_help_display.is_some()
        {
            return None;
        }
        let active = self.quick_guide.active.as_ref()?;
        let owner_dismiss = cx.entity().downgrade();
        match active {
            ActiveTip::FirstProfile { profile_name } => {
                if self.page != Page::Home || self.editor.is_some() {
                    return None;
                }
                let card_anchor = self.anchors.profile_card(profile_name);
                let target = if card_anchor.bounds_in(window).is_some() {
                    card_anchor
                } else {
                    self.anchors.profiles_section.clone()
                };
                let owner_ok = cx.entity().downgrade();
                let owner_shortcuts = cx.entity().downgrade();
                Some(
                    TeachingTip::new("tip-first-profile")
                        .target(&target)
                        .placement(FlyoutPlacementMode::TopEdgeAlignedLeft)
                        .icon(icon(ICON_PROFILES, 20.))
                        .title(tr!("first_profile_tip_title"))
                        .subtitle(tr!("first_profile_tip_body"))
                        .light_dismiss(true)
                        .preserve_focus(true)
                        .open(true)
                        .light_theme(theme.light)
                        .with_accent(theme.accent)
                        .action_button(tr!("configure_shortcuts"), move |_, _, cx| {
                            let _ = owner_shortcuts.update(cx, |panel, cx| {
                                panel.quick_guide.active = None;
                                panel.navigate(Page::Shortcuts, cx);
                            });
                        })
                        .close_button(tr!("got_it"), move |_, _, cx| {
                            let _ = owner_ok.update(cx, |panel, cx| {
                                panel.quick_guide.active = None;
                                cx.notify();
                            });
                        })
                        .on_dismiss(move |_, _, cx| {
                            let _ = owner_dismiss.update(cx, |panel, cx| {
                                panel.quick_guide.active = None;
                                cx.notify();
                            });
                        }),
                )
            }
            ActiveTip::Shortcuts => {
                if self.page != Page::Shortcuts {
                    return None;
                }
                let target = if self.anchors.shortcuts_primary.bounds_in(window).is_some() {
                    self.anchors.shortcuts_primary.clone()
                } else {
                    self.anchors.shortcuts_section.clone()
                };
                let owner_ok = cx.entity().downgrade();
                Some(
                    TeachingTip::new("tip-shortcuts")
                        .target(&target)
                        .placement(FlyoutPlacementMode::BottomEdgeAlignedRight)
                        .icon(icon("\u{e765}", 20.))
                        .title(tr!("shortcuts_tip_title"))
                        .subtitle(tr!("shortcuts_tip_body"))
                        .light_dismiss(true)
                        .preserve_focus(true)
                        .open(true)
                        .light_theme(theme.light)
                        .with_accent(theme.accent)
                        .close_button(tr!("got_it"), move |_, _, cx| {
                            let _ = owner_ok.update(cx, |panel, cx| {
                                panel.quick_guide.active = None;
                                cx.notify();
                            });
                        })
                        .on_dismiss(move |_, _, cx| {
                            let _ = owner_dismiss.update(cx, |panel, cx| {
                                panel.quick_guide.active = None;
                                cx.notify();
                            });
                        }),
                )
            }
            ActiveTip::Tour(step) => {
                let step = *step;
                if self.page != step.page() || (self.page == Page::Home && self.editor.is_some()) {
                    return None;
                }
                let (id, target, placement, glyph, title, body) = match step {
                    TourStep::Brightness => {
                        let has_external = self.active_displays().any(|d| d.can_power_off());
                        (
                            "tour-step-brightness",
                            self.anchors.brightness_section.clone(),
                            FlyoutPlacementMode::BottomEdgeAlignedLeft,
                            ICON_BRIGHTNESS,
                            tr!("brightness_tip_title"),
                            if has_external {
                                tr!("brightness_tip_body")
                            } else {
                                tr!("brightness_tip_body_internal")
                            },
                        )
                    }
                    TourStep::Profiles => (
                        "tour-step-profiles",
                        self.anchors.profiles_section.clone(),
                        FlyoutPlacementMode::TopEdgeAlignedLeft,
                        ICON_PROFILES,
                        tr!("profiles_tip_title"),
                        tr!("profiles_tip_body"),
                    ),
                    TourStep::Shortcuts => {
                        let target = if self.anchors.shortcuts_primary.bounds_in(window).is_some() {
                            self.anchors.shortcuts_primary.clone()
                        } else {
                            self.anchors.shortcuts_section.clone()
                        };
                        (
                            "tour-step-shortcuts",
                            target,
                            FlyoutPlacementMode::BottomEdgeAlignedRight,
                            "\u{e765}",
                            tr!("shortcuts_tip_title"),
                            tr!("shortcuts_tip_body"),
                        )
                    }
                };
                let badge = tr!("tour_step", current = step.index(), total = 3);
                let owner_prev = cx.entity().downgrade();
                let owner_next = cx.entity().downgrade();
                let footer = div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .when_some(step.prev(), |row, prev| {
                        row.child(
                            theme
                                .button("tour-back", tr!("back"), true, move |_, _, cx| {
                                    let _ = owner_prev.update(cx, |panel, cx| {
                                        panel.go_to_tour_step(prev, cx);
                                    });
                                })
                                .customize(|el| el.flex_1()),
                        )
                    })
                    .child(
                        theme
                            .styled_button(
                                "tour-next",
                                ButtonStyle::Accent,
                                true,
                                move |_, _, cx| {
                                    let _ = owner_next.update(cx, |panel, cx| {
                                        if let Some(next) = step.next() {
                                            panel.go_to_tour_step(next, cx);
                                        } else {
                                            panel.quick_guide.active = None;
                                            cx.notify();
                                        }
                                    });
                                },
                            )
                            .label(if step.next().is_some() {
                                tr!("next")
                            } else {
                                tr!("done")
                            })
                            .customize(|el| el.flex_1()),
                    );
                Some(
                    TeachingTip::new(id)
                        .target(&target)
                        .placement(placement)
                        .icon(icon(glyph, 20.))
                        .badge(badge)
                        .title(title)
                        .subtitle(body)
                        .footer(footer)
                        .show_close_x(true)
                        .light_dismiss(false)
                        .preserve_focus(false)
                        .open(true)
                        .light_theme(theme.light)
                        .with_accent(theme.accent)
                        .on_dismiss(move |_, _, cx| {
                            let _ = owner_dismiss.update(cx, |panel, cx| {
                                panel.quick_guide.active = None;
                                cx.notify();
                            });
                        }),
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tour_step_progression_and_pages_are_symmetric() {
        assert_eq!(TourStep::Brightness.index(), 1);
        assert_eq!(TourStep::Brightness.page(), Page::Home);
        assert_eq!(TourStep::Brightness.prev(), None);
        assert_eq!(TourStep::Brightness.next(), Some(TourStep::Profiles));

        assert_eq!(TourStep::Profiles.index(), 2);
        assert_eq!(TourStep::Profiles.page(), Page::Home);
        assert_eq!(TourStep::Profiles.prev(), Some(TourStep::Brightness));
        assert_eq!(TourStep::Profiles.next(), Some(TourStep::Shortcuts));

        assert_eq!(TourStep::Shortcuts.index(), 3);
        assert_eq!(TourStep::Shortcuts.page(), Page::Shortcuts);
        assert_eq!(TourStep::Shortcuts.prev(), Some(TourStep::Profiles));
        assert_eq!(TourStep::Shortcuts.next(), None);
    }

    #[test]
    fn escape_dismisses_highest_priority_overlay_one_at_a_time() {
        let mut panel = DisplayPanel::preview_panel();
        panel.sdr_help_display = Some("preview-1".into());
        panel.quick_guide.active = Some(ActiveTip::Tour(TourStep::Brightness));

        assert!(panel.dismiss_overlay_on_escape());
        assert!(panel.sdr_help_display.is_none());
        assert_eq!(
            panel.quick_guide.active,
            Some(ActiveTip::Tour(TourStep::Brightness))
        );

        assert!(panel.dismiss_overlay_on_escape());
        assert!(panel.quick_guide.active.is_none());
        assert!(!panel.dismiss_overlay_on_escape());
    }
}
