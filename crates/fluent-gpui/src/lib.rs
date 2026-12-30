//! Fluent-inspired controls for GPUI.

rust_i18n::i18n!("locales", fallback = "en");

mod controls;
mod generated;
mod material;
mod primitives;

pub use controls::{
    button::{Button, ButtonColors, ButtonTheme, ButtonVariant},
    check_box::{CheckBox, CheckState},
    combo_box::{ComboBox, ComboBoxItem, ComboBoxTheme},
    content_dialog::{ContentDialog, DialogAction},
    drop_down_button::DropDownButton,
    expander::Expander,
    flyout::{DismissReason, Flyout, FlyoutAnchor},
    hyperlink_button::HyperlinkButton,
    info_bar::{InfoBar, InfoSeverity},
    lists::{ListView, MenuCheckKind, MenuFlyout, MenuFlyoutItem},
    navigation_view::{
        NavigationFrame, NavigationPaneState, NavigationTheme, NavigationView, NavigationViewEntry,
        NavigationViewItem, NavigationViewItemHeader, NavigationViewItemSeparator,
        NavigationViewItemSeparatorOrientation, PaneDisplayMode, SettingsIcon,
    },
    progress_bar::ProgressBar,
    radio_button::{RadioButton, RadioButtons},
    scroll_viewer::ScrollViewer,
    settings::{SettingsCard, SettingsContentAlignment, SettingsExpander},
    slider::Slider,
    teaching_tip::TeachingTip,
    text_box::{TextBox, bind_text_box_keys},
    title_bar::TitleBar,
    toggle_switch::ToggleSwitch,
    tooltip::FluentTooltip,
};
#[cfg(windows)]
pub use controls::lists::StandaloneMenuHandle;
pub use material::{AcrylicTokens, MaterialSurface, MaterialTokens, SystemMaterial};
pub use primitives::flyout_placement::FlyoutPlacementMode;
